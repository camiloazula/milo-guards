//! Adding a unit that a wrapper or a script launches: the wrapper comes off and
//! the program it runs is added in its place, or the script it runs is split
//! in its own grammar.

use super::{
    add_aliased, add_plain, add_script, applet, assigned_before, both_readings, command_after,
    coproc_groups, coproc_opens_only, env_sets, fed, find_exec, fish_codes, fish_files,
    fish_launch, foreign_dialect, inner, is_assignment_word, is_ruby, is_shell, keeps_its_words,
    launch, loads_foreign, named, note_stepped_assignments, opens_group, repeat_opens_only,
    ruby_moved, runs_users_shell, runs_variable, sets_environment, shell_family, split_input,
    start, starts_command, time_is_program, tools, wrappers, zip_options, Hands, Launch, Operands,
    MAX_FISH_CODES, MAX_FORKS, MULTI_CALL,
};
use crate::detect::STARTS_NOTHING;
use crate::said::Said;
use crate::unit::{Arg, Reads, Split, Unit};
use crate::{dotglob, inline, startup, unit, Rule, Shell};

/// [`add_unit`], where at most `wrappers` more may come off and the first
/// launch is `given` when there is one (one reading of a line that
/// [`Launch::Either`] reads two ways). Both readings share the wrappers
/// left, so a line past them is too wrapped however it forks.
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(super) fn add_launched(
    split: &mut Split,
    mut unit: Unit,
    depth: usize,
    wrappers: usize,
    given: Option<Launch>,
) {
    unit.depth = depth;
    let mut given = given;
    for used in 0..wrappers {
        // `alias g=git; g clean -fdx` runs `git clean -fdx`.
        if given.is_none()
            && !unit.aliased
            && unit.shell == Shell::Posix
            && !unit.args.is_empty()
            && unit
                .program
                .known()
                .is_some_and(|name| split.is_alias(name))
            && add_aliased(split, &mut unit, depth, wrappers - used)
        {
            return;
        }
        // `env GLOBIGNORE=x bash -c '…'` hands the option to what it runs.
        if unit.args.iter().any(dotglob::assigns_hiding) {
            split.scope_hidden(true);
        }
        if unit.shell == Shell::Posix {
            if let Some(program) = unit.program.known() {
                // `command {rm,-rf,~}`: the shell spells the list out into
                // words, and the first is the program.
                if crate::path::brace_expansion(program) {
                    split.problem(
                        Rule::Unreadable,
                        "runs a program a brace list names, which cannot be read",
                        Some(program),
                    );
                    split.push(unit);
                    return;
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
            split.problem(
                Rule::Unknown,
                "runs a program only known when it runs",
                Some(unit.program.text()),
            );
            split.push(unit);
            return;
        };
        // `ruby -C DIR x.rb` runs the script in another folder.
        if given.is_none() && is_ruby(&key) && ruby_moved(&key, &unit).is_some() {
            split.starts_elsewhere();
        }
        // The words a brace list makes are one more reading of a command,
        // not of one whose own change to the line they would make again or
        // undo (an option it sets, a variable, a folder, a name it defines):
        // it is read as written, and a list in it is unknown.
        // A move to a folder a variable holds is read with each value, as one
        // the line may make.
        let moves = matches!(key.as_str(), "cd" | "chdir" | "pushd");
        if split.spelled_reading && keeps_its_words(&key, &unit) && !(split.valued_reading && moves)
        {
            // The reading with the values of variables is no list the guard
            // fails to spell out: it only is not made twice.
            if !split.valued_reading {
                split.unspelled(Some(unit.program.text()));
            }
            return;
        }
        // `ZIPOPT=-m zip …`: zip reads its options from there first, on
        // Windows too (`$env:ZIPOPT`, `set ZIPOPT=`).
        if key == "zip" && !split.zip_env.is_empty() {
            zip_options(split, &mut unit);
        }
        // What the line sets for the program where it runs, which a runner
        // reads (`npm_config_call='…' npx`).
        unit.argument_variables = split.argument_variables.clone();
        // The long options of the GNU programs the guard reads the options of
        // are read by their whole names (`cp --target=DIR`).
        if let Some(args) = crate::longs::whole(&key, &unit.args) {
            unit.args = args;
        }
        // `time` is the shell's word only where it is written bare and the
        // shell has it: a path (`/usr/bin/time`) and a plain `sh`'s `time`
        // are the program, which runs its first word.
        if key == "time" && (split.plain_sh || unit.program.text() != key) {
            unit.plain_time = true;
        }
        let input = fed(&unit) || split.inherits_input > 0;
        // `LD_PRELOAD=x.so cmd`: the program loads a library the line does
        // not show, once for the unit however many ways it reads.
        if given.is_none() && !STARTS_NOTHING.contains(&key.as_str()) {
            if let Some(library) = named::loaded_library(&unit) {
                split.problem(
                    Rule::Unknown,
                    "loads a library into the program",
                    Some(&library),
                );
            }
        }
        // What a tracer, `script` or `time` writes its own output to, once
        // for the unit however many ways it reads.
        if given.is_none() && unit.shell != Shell::Cmd {
            for output in tools::outputs(&key, &unit.args) {
                output_of(split, &unit, output, depth);
            }
            // What fish writes besides: its own output files, and what it
            // keeps for later shells.
            let code = if split.dialect == Some("fish") {
                fish_files::Code::Fish
            } else if split.other_shell {
                fish_files::Code::Other
            } else {
                fish_files::Code::Unknown
            };
            for file in fish_files::written(&key, &unit.args, unit.shell == Shell::Posix, code) {
                split.write(unit.shell, file);
            }
        }
        // `repeat 3; do rm -rf build; done`: the `do` the walk read as the
        // list of the `repeat` before it runs the command after it.
        if key == "do" && unit.shell == Shell::Posix && std::mem::take(&mut split.repeat_do) {
            given = Some(command_after(
                Operands::of(&unit, split.dialect == Some("fish")),
                0,
                true,
            ));
        }
        // A command the line names for the program in a variable it sets or
        // an option (`GIT_SSH_COMMAND='…' git fetch`) runs besides, once for
        // the unit however many ways it reads.
        if given.is_none() && shell_family(&key) == Some("fish") {
            let codes = fish_codes(&unit.args).codes.len();
            if codes > 1 && !split.count_fish_codes(codes, MAX_FISH_CODES) {
                split.problem(
                    Rule::Unknown,
                    "gives fish more commands than are read",
                    Some(unit.program.text()),
                );
                split.push(unit);
                return;
            }
        }
        let launched = if let Some(launched) = given.take() {
            launched
        } else if key == "start"
            && unit.shell == Shell::Posix
            && (split.on_windows() || split.mounted())
        {
            // Git Bash's `start` runs `cmd //c start`: cmd's `start`, which
            // runs the program after its title and options, a `//d` of them
            // the `/d` the shell hands it where the walk did not read it so
            // (a host that only names the mount, where the line without the
            // mount does not know `start`, so its effect is not known).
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
        } else {
            let fish = split.dialect == Some("fish");
            let launched = launch(&key, &unit, input, fish);
            let launched = if fish {
                fish_launch(&key, &unit, launched)
            } else {
                launched
            };
            both_readings(&key, named::with_commands(split, &key, &unit, launched))
        };
        // A runner that sets a project up from a file outside the workspace
        // runs that file's code (`bundle exec --gemfile=/x/Gemfile`, `uv run
        // --project /x`).
        // `time PATH=/tmp/e f`, `repeat 2 PATH=/tmp/e f`: the assignments the
        // word steps over are in front of the command after them.
        if unit.shell == Shell::Posix
            && (key == "coproc" || key == "do" || starts_command(&key, split.dialect))
        {
            note_stepped_assignments(split, &unit);
        }
        for (folder, windows_only) in wrappers::project_folders(&key, &unit) {
            split.project_file(&folder, unit.program.text(), unit.shell, windows_only);
        }
        if let Some(reason) = wrappers::bundle_note(&key, &unit) {
            split.problem(Rule::Unknown, reason, Some(unit.program.text()));
        }
        // The command `npm_config_call` sets runs once for each `npx`: its
        // readings are bounded as a line's own text is.
        if let Launch::Script(_, script, _) = &launched {
            if runs_variable(&key, &unit, script) && !unit::read_from_variable(split, script.text())
            {
                split.push(unit);
                return;
            }
        }
        // `env X=1 cmd` and `env -u X cmd` change the program's environment,
        // as `coproc X=1 cmd` and `time X=1 cmd` do.
        if split.kept.on && unit.shell != Shell::Cmd {
            let names = match key.as_str() {
                "env" => env_sets(&unit.args),
                key if unit.shell == Shell::Posix
                    && (key == "coproc" || starts_command(key, split.dialect)) =>
                {
                    assigned_before(&unit, &launched, split.dialect == Some("fish"))
                }
                _ => Vec::new(),
            };
            for name in names {
                split.set(&name);
            }
        }
        let elsewhere = matches!(launched, Launch::Elsewhere(..));
        match launched {
            // The wrapper starts what it runs in a folder of its own, and
            // takes no more of the wrappers left for that.
            Launch::In(folder, shell, inner) => {
                split.start_in(&folder, shell.unwrap_or(unit.shell));
                add_launched(split, unit, depth, wrappers - used, Some(*inner));
                return;
            }
            Launch::Unsure(reason, inner) => {
                split.problem(Rule::Unknown, reason, Some(unit.program.text()));
                add_launched(split, unit, depth, wrappers - used, Some(*inner));
                return;
            }
            Launch::Plain(inner) => {
                add_plain(split, unit, depth, (wrappers, used), *inner);
                return;
            }
            Launch::Either(first, second) => {
                if !split.fork(MAX_FORKS) {
                    split.problem(
                        Rule::Unreadable,
                        "reads in too many ways to judge each",
                        Some(unit.program.text()),
                    );
                    split.push(unit);
                    return;
                }
                let left = wrappers - used;
                // Each reading starts where the line is: a folder the first
                // starts its program in is not the second's.
                let folders = split.folders_mark();
                add_launched(split, unit.clone(), depth, left, Some(*first));
                split.leave_folders(folders);
                add_launched(split, unit, depth, left, Some(*second));
                return;
            }
            Launch::Itself => {
                // `coproc NAME {` with the group's commands on the lines
                // after it runs nothing of its own: what runs is read there,
                // and the `}` that closes the group is taken off by the walk.
                if key == "coproc" && unit.shell == Shell::Posix && unit.wrappers.is_empty() {
                    if let Some(groups) = coproc_opens_only(&unit.args) {
                        split.open_groups += groups;
                        return;
                    }
                }
                // `repeat 3 {` and `repeat 3 do` with the body on the lines
                // after them, and `repeat 3` with its body the statement
                // after it.
                if key == "repeat" && unit.shell == Shell::Posix {
                    if let Some((groups, opens_do)) = repeat_opens_only(&unit.args) {
                        split.begin_repeat(opens_do, false);
                        split.open_groups += groups;
                        return;
                    }
                    split.repeat_alone |= unit.args.len() == 1;
                }
                // What `find` picks is handed to the programs its `-exec` runs.
                let first = split.units.len();
                if key == "find" && unit.shell == Shell::Posix {
                    find_exec(split, &unit, depth);
                }
                let execs = first..split.units.len();
                // `NODE_OPTIONS='--require ./x.js' npm test`: every node the
                // program starts loads the module first, code the line does
                // not show. A builtin that starts nothing starts no node.
                if !STARTS_NOTHING.contains(&key.as_str()) {
                    if let Some(value) = split.node_options.preload() {
                        let value = value.text().to_string();
                        split.problem(
                            Rule::Unknown,
                            "loads code through NODE_OPTIONS that the guard does not read",
                            Some(&value),
                        );
                    }
                }
                let at = split.units.len();
                split.push(unit);
                split.nest(execs, at..at + 1);
                return;
            }
            Launch::Runs(start) => {
                unit = runs_after(split, unit, key, start, depth);
            }
            Launch::Input { start, replace } => {
                unit = runs_from_input(split, unit, key, start, replace);
            }
            Launch::Replace(replacement) => {
                // A package runner puts a venv or `node_modules/.bin` on
                // `PATH`, passes npm's config on as environment variables
                // and loads `--env-file`; `bun run` loads `.env`. What it
                // starts has an environment the line does not show.
                split.environment += 1;
                // `Start-Process -RedirectStandardInput f` feeds the program
                // it starts the file, which is the next unit.
                if key == "start-process" {
                    if let Some(file) = wrappers::standard_input(&unit) {
                        let at = split.units.len();
                        split.redirect(at..at + 1, file, true);
                    }
                }
                unit = *replacement;
            }
            Launch::Script(shell, script, source) | Launch::Elsewhere(shell, script, source) => {
                add_script(split, unit, &key, shell, (script, source), elsewhere, depth);
                return;
            }
            Launch::Commands {
                shell,
                commands,
                moves,
            } => {
                // `split --filter` hands each piece of its file to the
                // command's input.
                let input = (key == "split")
                    .then(|| split_input(&key, &unit.args))
                    .flatten();
                let start = split.units.len() + 1;
                // fish's `-c` commands are fish's own.
                let plain = std::mem::take(&mut split.plain_reading);
                let (outer, outer_other, outer_plain) =
                    (split.dialect, split.other_shell, split.plain_sh);
                if is_shell(&key) {
                    split.dialect = foreign_dialect(&key);
                    // A shell other than fish (`bash`, `zsh`, `tcsh`): what
                    // it is given is not fish's.
                    split.other_shell = split.dialect != Some("fish");
                } else if runs_users_shell(&key) {
                    split.dialect = None;
                    split.other_shell = false;
                }
                split.plain_sh = time_is_program(&key, outer_plain, plain);
                run_commands(split, unit, shell, commands, moves, depth);
                (split.dialect, split.other_shell, split.plain_sh) =
                    (outer, outer_other, outer_plain);
                if let Some(file) = input {
                    let end = split.units.len();
                    if start < end {
                        split.redirect(start..end, file, true);
                    }
                }
                return;
            }
            Launch::Inline(language, code) => {
                // The paths in the code are read as POSIX ones, and a command it
                // runs as a POSIX shell line: on Windows they are neither.
                if unit.shell != Shell::Posix {
                    unit.reads = Reads::Interpreter;
                    split.push(unit);
                    return;
                }
                // Code node is told to run from a `data:` URL first is not read.
                if loads_foreign(&key, &unit, split) {
                    unit.reads = Reads::Interpreter;
                    split.push(unit);
                    return;
                }
                let at = split.units.len();
                split.push(unit);
                inline::apply_all(split, at, language, &code, depth + 1);
                split.launch_done();
                return;
            }
            Launch::Encoded => {
                split.problem(
                    Rule::Unknown,
                    "runs an encoded script that cannot be read",
                    None,
                );
                split.push(unit);
                return;
            }
            Launch::Downloaded => {
                split.problem(Rule::RunDownloaded, Said::downloaded_script(), None);
                split.push(unit);
                return;
            }
            Launch::Unread(script) => {
                unread_script(split, &script);
                split.push(unit);
                return;
            }
            // `python3 < <(curl -s https://x)`: the code it reads is a
            // download, as `python3 <(curl -s https://x)` runs one.
            Launch::Reads(_)
                if unit
                    .stdin
                    .as_ref()
                    .is_some_and(|input| input.text() == crate::posix::DOWNLOADED_INPUT) =>
            {
                split.problem(Rule::RunDownloaded, Said::downloaded_script(), None);
                split.push(unit);
                return;
            }
            Launch::Reads(reads) => {
                // An interpreter given a here-document or here-string of plain
                // text reads that as its code, unless node is also told to load
                // code from a `data:` URL first: that code runs and is not read,
                // so the line stays unknown whatever its input holds.
                let data = loads_foreign(&key, &unit, split);
                let source = match (reads, inline::language(&key), &unit.stdin) {
                    (Reads::Interpreter, Some(language), Some(Arg::Known(code))) if !data => {
                        Some((language, code.clone()))
                    }
                    _ => None,
                };
                if let Some((language, code)) = source {
                    split.push(unit);
                    inline::apply_input(split, language, &code, depth + 1);
                    return;
                }
                unit.reads = reads;
                split.push(unit);
                return;
            }
            Launch::Opaque(reason) => {
                split.problem(Rule::Unreadable, reason, Some(unit.program.text()));
                split.push(unit);
                return;
            }
        }
    }
    split.problem(
        Rule::Unreadable,
        "wraps a program in too many others to read",
        None,
    );
    split.push(unit);
}

/// A variable the command is given a value only known when it runs for may
/// be one the shell or the program reads (`time RUBYOPT=$X ruby x.rb`): the
/// line is unknown, as a program only known when it runs was before the word
/// was stepped over. `own` are the words before the command.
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

/// What `unit`, a wrapper `key` that runs the program at `start` with the
/// arguments after it (`sudo rm -rf x`, `env X=1 cmd`), runs, after noting
/// what it hands that program. A function of its own, so that what it holds
/// is not on the stack of [`add_launched`] in the deepest walk of a nested
/// line.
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
    // `coproc { … }`, `time { … }`, `! { … }`, `repeat 3 { … }`: the `}`
    // that closes the group is a command of its own to the grammar, and
    // runs nothing.
    // So is the `done` that closes the list of a `do` the walk read as a
    // `repeat`'s (`repeat 3; do { …; }; done`).
    if unit.shell == Shell::Posix
        && (key == "coproc" || key == "do" || starts_command(&key, split.dialect))
    {
        // zsh's `repeat N` runs what comes after its count again and again:
        // a loop whose body the grammar does not see. Its body is a group
        // or a list after `do` when one follows the count, or else the
        // chain of `&&`, `||` and `|` the command after it starts.
        if key == "repeat" {
            let after = own.get(1).and_then(Arg::known);
            split.begin_repeat(
                after == Some("do"),
                !after.is_some_and(|word| word == "do" || opens_group(word)),
            );
        }
        let program = if opens_group(&key) {
            key.matches('{').count()
        } else {
            0
        };
        split.open_groups += program + coproc_groups(own);
        unknown_assignment(split, own);
    }
    // `env X=$(f) cmd`, `env PATH=$PATH:/x make`: as `time` does.
    if key == "env" && unit.shell == Shell::Posix {
        unknown_assignment(split, own);
    }
    split.environment += usize::from(sets_environment(&key, &unit, start, split.dialect));
    split
        .node_options
        .extend(wrappers::node_options(&unit.args, start));
    split
        .python_path
        .extend(wrappers::python_path(&unit.args, start));
    for (name, value) in wrappers::zip_env(&unit.args, start) {
        split.zip_env.set(name, &value, false, true);
    }
    // `env -u ZIPOPT zip`: the variable is out of the program's environment.
    if key == "env" {
        for name in wrappers::env_unset(&unit.args, start) {
            split.forget(name.as_deref(), true);
        }
    }
    for (name, value) in wrappers::tf_cli_args(&unit.args, start) {
        // The wrapper's own, which the program has and the line does not.
        split.note_argument_variable_as(name, value, false);
    }
    // `env BASH_ENV=f bash`: the shell it starts runs `f`.
    let files = if key == "env" && unit.shell == Shell::Posix {
        startup::env(split, &unit.args[..start], depth)
    } else {
        Vec::new()
    };
    let multi_call = MULTI_CALL.contains(&key.as_str());
    unit = inner(unit, key, start, &Hands::Nothing);
    if multi_call {
        applet(&mut unit);
    }
    for file in files {
        if !startup::push(&mut unit.startup, file) {
            split.startup_overflow();
        }
    }
    unit
}

/// What `unit`, a wrapper `key` that runs the program at `start` with what
/// it reads on its input (`xargs rm`), runs, after noting what it hands
/// that program; `replace` is the word it puts each item in place of. A
/// function of its own, as [`runs_after`] is.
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
            let at = split.units.len();
            split.read(unit.shell, file.clone());
            split.redirect(at..at + 1, file, true);
        }
    }
    split.environment += usize::from(sets_environment(&key, &unit, start, split.dialect));
    split
        .node_options
        .extend(wrappers::node_options(&unit.args, start));
    split
        .python_path
        .extend(wrappers::python_path(&unit.args, start));
    for (name, value) in wrappers::zip_env(&unit.args, start) {
        split.zip_env.set(name, &value, false, true);
    }
    for (name, value) in wrappers::tf_cli_args(&unit.args, start) {
        // The wrapper's own, which the program has and the line does not.
        split.note_argument_variable_as(name, value, false);
    }
    let hands = replace.map_or(Hands::After, Hands::Where);
    unit = inner(unit, key, start, &hands);
    unit
}

/// Add what a wrapper writes its own output to (see [`tools::outputs`]): a
/// file is written as a redirect writes it, from where the wrapper runs, and
/// a command it pipes the output to is a script of its own for a POSIX
/// shell.
pub(super) fn output_of(split: &mut Split, unit: &Unit, output: tools::Output, depth: usize) {
    let shell = unit.shell;
    match output {
        tools::Output::File(file) => split.write(shell, file),
        tools::Output::Command(Arg::Known(command)) => {
            // Placed at the command: what it pipes to is no argument of
            // its own.
            split.launch_done();
            unit::script_in(split, &command, Shell::Posix, depth + 1, false);
        }
        tools::Output::Command(command) => split.problem(
            Rule::Unknown,
            "pipes its output to a command only known when it runs",
            Some(command.text()),
        ),
    }
}

/// A script only known when it runs: a download when it is a process
/// substitution that downloads (`bash <(curl …)`), and not read otherwise.
pub(super) fn unread_script(split: &mut Split, script: &Arg) {
    if split.downloads.contains(script.text()) {
        split.problem(Rule::RunDownloaded, Said::downloaded_script(), None);
    } else {
        split.problem(
            Rule::Unknown,
            "runs a script only known when it runs",
            Some(script.text()),
        );
    }
}

/// Add `unit`, an archiver, and the `commands` it runs through `shell`
/// besides, each nested under it, from a folder only known when it runs
/// when it `moves`. A function of its own, so that its locals are not on
/// the stack of [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn run_commands(
    split: &mut Split,
    unit: Unit,
    shell: Shell,
    commands: Vec<Arg>,
    moves: bool,
    depth: usize,
) {
    let at = split.units.len();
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
        let outer = split.hidden_snapshot();
        if split.scoped_hidden() {
            split.hide_for_script();
        }
        // `tar -C dir` runs it from `dir`, or from where the line was:
        // which, only the order of the run shows.
        let outer_dir = moves.then(|| split.dir_snapshot());
        if moves {
            split.move_unknown("the folder it runs in");
        }
        let first = split.units.len();
        // Placed at the command: the archiver's arguments say what it
        // runs, not where in them it is.
        split.launch_done();
        unit::script_in(split, &text, shell, depth + 1, false);
        if let Some(place) = outer_dir {
            split.restore_dir(place);
        }
        split.nest(at..at + 1, first..split.units.len());
        split.restore_hidden(outer);
    }
}

/// Say what the options of the wrapper `key`, the arguments before the
/// program at `start`, do: `time -o FILE` writes, an option the guard does
/// not know is not read. For `effect` only.
pub(super) fn note_wrapper(split: &mut Split, key: &str, unit: &Unit, start: usize) {
    if split.kept.on {
        let own = unit.args.get(..start).unwrap_or_default();
        split.wrapped(crate::effect::wrapper(key, own));
    }
}
