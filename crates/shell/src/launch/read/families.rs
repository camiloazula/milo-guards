//! What each program does with the rest of its arguments, by its name.
//!
//! [`launch`] reads a program's word and picks the reader of its family, from
//! the `FAMILIES` table. [`inner`] builds the unit a wrapper hands the program
//! it runs.

use super::alias_words::{aliases, unread_alias};
use super::commands::{
    command_after, coproc, is_stdin, opens_group, sourced, CommandPrefixArgs, StartedBy, BODY,
    COMPOUND,
};
use super::git;
use super::interpreters;
use super::interpreters::{
    bun, deno, interpreter, is_interpreter, is_shell, shell, trap, InterpreterInput,
};
use super::launchers;
use super::named_commands;
use super::nix;
use super::option_readers::{
    after_getopt, after_options, after_options_by, each_script, join, runs, WrapperWord, MULTI_CALL,
};
use super::packages;
use super::parallel;
use super::programs::{
    archiver, aria2c, bwrap, emulated, expression_script, faketime, fzf, man_commands, mapfile,
    proot, strip_program,
};
use super::simple::SimpleWrapper;
use super::split_output_files::split_filter;
use super::sudo::{sudo, RUN0_VALUES};
use super::tools;
use super::wrappers;
use super::wrappers::{
    cmd, env, folder_option, getopt, in_folder, powershell, rsh, runner, start, start_process,
    tmux, xargs, ShortValue,
};
use crate::launch::Launch;
use crate::located::Source;
use crate::unit::{
    has_flag, unknown_start, Arg, ArgMarks, Form, InputReader, OptionArgs, OptionSpec, Unit,
};
use crate::{unit, Shell};

/// What a wrapper hands the program it runs, besides its arguments.
pub(in crate::launch) enum Hands {
    Nothing,
    /// Its input, after the arguments (`xargs rm`).
    After,
    /// Its input, in each argument holding this text (`xargs -I{} rm {}`).
    Where(String),
}

impl Hands {
    /// Hands the input to the `args` of the program a wrapper runs.
    ///
    /// Each argument it adds gets a mark in `lookalikes`.
    fn hand(&self, args: &mut Vec<Arg>, lookalikes: &mut Vec<bool>) {
        match self {
            Hands::Where(replace) => {
                for arg in args.iter_mut() {
                    if arg
                        .known()
                        .is_some_and(|text| text.contains(replace.as_str()))
                    {
                        *arg = Arg::Input;
                    }
                }
            }
            Hands::After => {
                args.push(Arg::Input);
                if !lookalikes.is_empty() {
                    lookalikes.push(false);
                }
            }
            Hands::Nothing => {}
        }
    }
}

/// Returns the unit a wrapper named `key` runs: the program at `start`.
///
/// The program is handed what `hands` says.
pub(in crate::launch) fn inner(unit: Unit, key: String, start: usize, hands: &Hands) -> Unit {
    let mut lookalikes = unit.lookalikes_after(start);
    // A `time` written quoted or escaped is the program, wherever it stands,
    // and so is the one a program `time` runs.
    let plain_time = unit.lookalike(start) || unit.form.plain_time;
    let Unit {
        shell,
        args,
        mut wrappers,
        stage,
        stdin,
        startup,
        depth,
        names,
        line_part,
        words,
        ..
    } = unit;
    // What is left keeps its words, and which of them only read as
    // assignments; what the wrapper hands it after them has none.
    let mut words = words.after(start);
    if matches!(hands, Hands::After) {
        words.push(None);
    }
    let mut rest = args.into_iter().skip(start);
    let program = rest.next().unwrap_or(Arg::Unknown(String::new()));
    let mut args: Vec<Arg> = rest.collect();
    hands.hand(&mut args, &mut lookalikes);
    wrappers.push(key);
    Unit {
        arg_marks: ArgMarks::of_lookalikes(lookalikes),
        form: Form {
            plain_time,
            ..Form::default()
        },
        wrappers,
        stdin,
        startup,
        depth,
        names,
        line_part,
        words,
        ..Unit::new(shell, program, args, stage)
    }
}

/// What a program is called with.
///
/// It holds the program's word, the unit, and what the line says about its
/// input.
#[derive(Clone, Copy)]
struct ProgramCall<'a> {
    key: &'a str,
    unit: &'a Unit,
    args: &'a [Arg],
    /// Whether the program is handed an input of its own.
    ///
    /// The input is a pipe, a file, or what the shell whose script runs it was
    /// handed (see [`fed`]).
    input: bool,
    fish: bool,
}

impl<'a> ProgramCall<'a> {
    /// Whether the line is not cmd's.
    ///
    /// The Unix tools run from a POSIX shell or from PowerShell (which runs
    /// them on Linux and macOS), never from cmd.
    fn not_cmd(&self) -> bool {
        self.unit.shell != Shell::Cmd
    }

    /// Whether the line is a POSIX shell's.
    fn posix(&self) -> bool {
        self.unit.shell == Shell::Posix
    }

    /// Returns the operands of the words that start a command of their own.
    fn operands(&self) -> CommandPrefixArgs<'a> {
        CommandPrefixArgs::of(self.unit, self.fish)
    }
}

/// What the walk knows of where a program is launched.
#[derive(Clone, Copy)]
pub(in crate::launch) struct Launched {
    /// Whether the program is handed an input of its own.
    ///
    /// The input is a pipe, a file, or what the shell whose script runs it was
    /// handed (see [`fed`]).
    pub(in crate::launch) input: bool,
    /// Whether the commands are fish's.
    pub(in crate::launch) fish: bool,
}

/// Returns what the program `key` of `unit` runs, if it runs another.
pub(in crate::launch) fn launch(key: &str, unit: &Unit, launched: Launched) -> Launch {
    let call = ProgramCall {
        key,
        unit,
        args: &unit.args,
        input: launched.input,
        fish: launched.fish,
    };
    FAMILIES
        .iter()
        .find_map(|family| family(&call))
        .unwrap_or(Launch::Itself)
}

/// Returns the families of programs that [`launch`] asks in turn.
///
/// The first that knows the program answers, so a program two of them could
/// read is read by the earlier one.
const FAMILIES: &[fn(&ProgramCall<'_>) -> Option<Launch>] = &[
    rails_or_rake,
    options_only_wrappers,
    privilege,
    script_options,
    command_words,
    spawners,
    tool_runners,
    alias_definition,
    multi_call,
    command_starts,
    sandboxes,
    given_commands,
    shell_builtins,
    package_runners,
    commands_in_options,
    scripting_programs,
    windows_shells,
    editor,
    windows_starts,
    windows_launchers,
    session_runners,
    file_finders,
];

/// Returns what `rails`, `rake`, `spring rails` and `ruby bin/rails` run.
///
/// It also gives the template `LOCATION` of the environment names.
fn rails_or_rake(call: &ProgramCall<'_>) -> Option<Launch> {
    let (task, rest) = match interpreters::rails_or_rake(call.key, call.args)? {
        Err(word) => return Some(Launch::Unread(word.clone())),
        Ok(found) => found,
    };
    let launch = match task {
        interpreters::RubyTask::Rails => interpreters::rails(rest),
        interpreters::RubyTask::Rake => interpreters::rake(rest),
    };
    // What the arguments run first, or else the environment's.
    Some(match (&launch, template_of_environment(call.unit, rest)) {
        (Launch::Itself | Launch::Reads(_), Some(template)) => template,
        _ => launch,
    })
}

/// Returns the template the variable `LOCATION` names for the arguments `rest` of
/// `rails` or `rake`.
///
/// Every value it is given may be the template, and the riskiest of them counts
/// (a download, then any other).
fn template_of_environment(unit: &Unit, rest: &[Arg]) -> Option<Launch> {
    let values = unit.argument_variables.ruby_values();
    let overflow = unit.argument_variables.ruby_overflow();
    let past = Arg::Unknown("variables set past what is read".to_string());
    let mut template = None;
    for location in values
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("LOCATION"))
        .map(|(_, value)| *value)
        .chain((overflow.same_case || overflow.other_case).then_some(&past))
    {
        if let Some(found) = interpreters::template_from(rest, Some(location)) {
            if matches!(found, Launch::Downloaded) {
                return Some(found);
            }
            template.get_or_insert(found);
        }
    }
    template
}

/// Reads the wrappers that run the program after their own options (see
/// [`SimpleWrapper`]).
///
/// They do nothing else.
fn options_only_wrappers(call: &ProgramCall<'_>) -> Option<Launch> {
    SimpleWrapper::named(call.key, call.unit.shell).map(|wrapper| wrapper.launch(call.args))
}

/// Reads `sudo` and its relatives.
///
/// They start the command in a folder or as another user.
///
/// They are read from any shell that has them.
fn privilege(call: &ProgramCall<'_>) -> Option<Launch> {
    let args = call.args;
    Some(match call.key {
        // `sudo -D DIR` (`--chdir`) starts the command in `DIR`.
        "sudo" => sudo(args),
        "gsudo" => launchers::gsudo(args),
        // systemd's own `sudo`, and a command started as a transient unit.
        "run0" if call.not_cmd() => {
            let start = after_options(args, RUN0_VALUES);
            started_in(
                args,
                start,
                &["-D", "--chdir"],
                RUN0_VALUES,
                runs(args, start),
            )
        }
        _ => return None,
    })
}

/// Returns the programs that run a script given in one of their options.
///
/// They are `rsync -e`, zsh's `emulate -c` and `su -c`.
fn script_options(call: &ProgramCall<'_>) -> Option<Launch> {
    let args = call.args;
    let script = |script: Option<Arg>| {
        script.map_or(Launch::Itself, |command| {
            Launch::Script(Shell::Posix, command, Source::NONE)
        })
    };
    Some(match call.key {
        // `rsync -e CMD` runs CMD here to reach the other side.
        "rsync" if call.not_cmd() => script(rsh(args)),
        // zsh's `emulate MODE -c ARG` runs ARG in that mode.
        "emulate" if call.not_cmd() => script(emulated(args)),
        "su" => su(args),
        _ => return None,
    })
}

/// Reads `env`, and the words that run the program after their own options.
///
/// Those words are `time`, `exec` and `command`.
fn command_words(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall { unit, args, .. } = *call;
    let not_cmd = call.not_cmd();
    Some(match call.key {
        // Git for Windows ships `env.exe`: cmd and PowerShell run it as a
        // wrapper too.
        "env" => env(unit),
        // bash's and zsh's `time` times a whole command. That command may be a
        // group or a negation the grammar does not read after it (`time { cmd;
        // }`, `time ! cmd`, `time X=1 cmd`).
        "time" if not_cmd => {
            let start = after_options_by(args, |text, next| {
                getopt(text, next, &tools::TIME_OPTIONS).word
            });
            match start {
                Some(start) if call.posix() => {
                    command_after(call.operands(), start, StartedBy::Other)
                }
                start => runs(args, start),
            }
        }
        // Homebrew's name for GNU `time`, a program and never a shell's
        // word: it runs the program after its options.
        "gtime" if not_cmd => runs(
            args,
            after_options_by(args, |text, next| {
                getopt(text, next, &tools::TIME_OPTIONS).word
            }),
        ),
        "exec" if call.posix() => runs(args, after_getopt(args, "a", &[])),
        "command" if call.posix() => {
            if has_flag(args, Some('v'), None) || has_flag(args, Some('V'), None) {
                Launch::Itself
            } else {
                runs(args, after_options(args, &[]))
            }
        }
        _ => return None,
    })
}

/// Reads `xargs` and `parallel`, which run a program with what their input
/// gives.
fn spawners(call: &ProgramCall<'_>) -> Option<Launch> {
    if !call.not_cmd() {
        return None;
    }
    match call.key {
        "xargs" => Some(xargs(call.args)),
        "parallel" => Some(parallel::parallel(
            call.args,
            InterpreterInput::of(call.input),
        )),
        _ => None,
    }
}

/// Reads tracers, runners in a guest or with secrets, and similar tools.
///
/// Each runs the program after its own options.
fn tool_runners(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall {
        key, unit, args, ..
    } = *call;
    let not_cmd = call.not_cmd();
    Some(match key {
        // Tracers and runners that run the program after their options.
        "strace" if not_cmd => tools::strace(args),
        "ltrace" if not_cmd => tools::ltrace(args),
        "script" if not_cmd => tools::script(args),
        "ssh-agent" if not_cmd => tools::ssh_agent(args),
        "chronic" if not_cmd => tools::chronic(args),
        "launchctl" if not_cmd => tools::launchctl(unit),
        "lima" if not_cmd => tools::lima(args),
        "limactl" if not_cmd => tools::limactl(args),
        "nix" if not_cmd => nix::nix(unit),
        "nix-shell" if not_cmd => nix::nix_shell(args),
        // GNU parallel's `sem` is `parallel --semaphore`.
        "sem" if not_cmd => parallel::sem(args),
        // Runners that load secrets into the command's environment first.
        "aws-vault" if not_cmd => tools::aws_vault(args),
        "doppler" | "infisical" | "op" => tools::secrets_run(key, unit),
        "direnv" if not_cmd => tools::direnv(args),
        "dotenv" if not_cmd => tools::dotenv(args),
        // `wsl` runs its words in a Linux shell, from any shell of Windows.
        "wsl" => tools::wsl(args),
        "flock" if not_cmd => tools::flock(args),
        // `cargo $X` may be any command of cargo's, or a program it finds.
        "cargo" => tools::cargo(args),
        // `nsenter -t 1 -a cmd` runs `cmd` in the init process's namespaces.
        "nsenter" if not_cmd => tools::nsenter(args),
        _ => return None,
    })
}

/// Reads `alias f='cat .env'`, after which a call of `f` runs the value.
///
/// The value is read as a script where it is defined, as a function's body is.
/// Each `NAME=VALUE` is read apart where the script is.
///
/// A dynamic word (`alias x="$CMD"`) may define any alias with any value. So a
/// later call of it runs a script the guard does not see, and the definition is
/// that script. The aliases it defines in full are read as well, so a call of
/// one is judged by what it runs.
fn alias_definition(call: &ProgramCall<'_>) -> Option<Launch> {
    if call.key != "alias" || !call.posix() {
        return None;
    }
    let args = call.args;
    let known = aliases(args).first().map_or(Launch::Itself, |(_, value)| {
        Launch::Script(Shell::Posix, Arg::Known((*value).to_string()), Source::NONE)
    });
    Some(match (unread_alias(args), known) {
        (Some(word), Launch::Itself) => Launch::Unread(word.clone()),
        (Some(word), known) => {
            Launch::Either(Box::new(known), Box::new(Launch::Unread(word.clone())))
        }
        (None, known) => known,
    })
}

/// Reads a program that runs another it names, as busybox runs its applet.
///
/// An example is `xtables-nft-multi iptables -F`, which runs the firewall
/// program.
fn multi_call(call: &ProgramCall<'_>) -> Option<Launch> {
    (call.not_cmd() && MULTI_CALL.contains(&call.key)).then(|| runs(call.args, Some(0)))
}

/// Returns the words that start a command of their own, which the grammar reads apart.
///
/// The grammar does not read them as it does a program. They are fish's
/// `and`, zsh's `noglob` and `repeat`, `coproc`, a group or a negation, and
/// the words of a compound command cut into pieces.
fn command_starts(call: &ProgramCall<'_>) -> Option<Launch> {
    if !call.posix() {
        return None;
    }
    let args = call.args;
    Some(match call.key {
        // fish chains commands with `; and cmd`, `; or cmd` and `not cmd`;
        // read with the POSIX grammar, the word is the program and the
        // command its arguments. A POSIX program with one of these names is
        // rare enough to read the same way.
        "and" | "or" | "not" => runs(args, Some(0)),
        // zsh's precommand modifiers `noglob`, `nocorrect` and `-` take no
        // options. The next word is the program (`noglob -- rm` runs a program
        // named `--`). A POSIX program of one of these names is rare enough to
        // read the same way. In zsh, `nocorrect` is part of the command, which
        // takes its assignments after it too (`nocorrect NAME=v cmd`).
        "nocorrect" => command_after(call.operands(), 0, StartedBy::Other),
        "noglob" | "-" => runs(args, Some(0)),
        // `coproc` starts a command in the background. A simple command
        // takes no name (`coproc NAME cmd` runs a program called `NAME`),
        // a group may: `coproc { cmd; }`, `coproc NAME { cmd; }`. The
        // grammar has no `coproc`, so a group reads as the word `{` and the
        // commands after it, and what comes after is judged as it is.
        "coproc" => coproc(call.operands()),
        // The grammar does not read a group or a negation after a word that
        // starts a command of its own (`time`, `!`, `coproc`, zsh's
        // `repeat`). There `{` and `!` are programs, and the command after
        // them is what runs (`! { cmd; }`).
        key if key == "!" || opens_group(key) => {
            command_after(call.operands(), 0, StartedBy::Other)
        }
        // zsh's `repeat N` runs the command or group after the count N
        // times, or the list between `do` and `done`.
        "repeat" => match args.first() {
            Some(_) => command_after(call.operands(), 1, StartedBy::Repeat),
            None => Launch::Itself,
        },
        // A loop, a conditional or a function the grammar cut into pieces
        // (`! for …; do …; done`, `time if …`), its body behind the program
        // `do` or `then`.
        key if COMPOUND.contains(&key) => {
            Launch::Opaque("starts a compound command that cannot be read")
        }
        // The body of a loop or a conditional the grammar cut off from the
        // words that open it. Examples are zsh's `repeat 3; do cmd; done` (zsh
        // skips the separators after the count), or a loop after `time` or `!`.
        // A line the shell runs never has a program of these names.
        key if BODY.contains(&key) => {
            Launch::Opaque("runs the body of a loop or a conditional that cannot be read")
        }
        // A `{` stuck to a word (`! {rm -rf ~;}`): zsh runs a group, the
        // grammar reads a program of that name.
        key if key.starts_with('{') => {
            Launch::Opaque("starts a group whose commands cannot be read")
        }
        _ => return None,
    })
}

/// Reads sandboxes and fakers, which map the file system or the clock.
///
/// They do so for the program they run.
fn sandboxes(call: &ProgramCall<'_>) -> Option<Launch> {
    if !call.not_cmd() {
        return None;
    }
    let args = call.args;
    match call.key {
        "faketime" => Some(faketime(args)),
        // bubblewrap and proot run the program in a file system they map, so
        // a path it names may be any folder of the machine.
        "bwrap" => Some(bwrap(args)),
        "proot" => Some(proot(args)),
        _ => None,
    }
}

/// Returns the programs that run a command given as an argument, an option or input.
///
/// They are `entr`, `man`, `fzf`, `tmux`, `at` and `watch`.
fn given_commands(call: &ProgramCall<'_>) -> Option<Launch> {
    if !call.not_cmd() {
        return None;
    }
    let args = call.args;
    Some(match call.key {
        // `entr cmd` runs `cmd` each time a file changes; `-s` hands its first
        // argument to a shell.
        "entr" => match after_options(args, &[]) {
            Some(start) if has_flag(args, Some('s'), None) => {
                args.get(start).map_or(Launch::Itself, |script| {
                    Launch::Script(Shell::Posix, script.clone(), Source::arg(script))
                })
            }
            start => runs(args, start),
        },
        // `man -P CMD` and fzf's `--preview CMD` hand a command to a shell.
        "man" => man_commands(args)
            .into_iter()
            .map(|command| Launch::Script(Shell::Posix, command, Source::NONE))
            .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
            .unwrap_or(Launch::Itself),
        "fzf" => fzf(args),
        "tmux" => tmux(args),
        // `at`/`batch` run the commands piped into them through a shell.
        "at" | "batch" => Launch::Reads(InputReader::Shell),
        "watch" => {
            let start = after_options(args, &["-n", "--interval"]);
            match start {
                Some(start) if has_flag(args, Some('x'), Some("exec")) => Launch::Runs(start),
                Some(start) => Launch::Script(
                    Shell::Posix,
                    join(&args[start..]),
                    Source::joined(&args[start..]),
                ),
                None => Launch::Itself,
            }
        }
        _ => return None,
    })
}

/// Returns the builtins that run a script or read one: `eval`, `trap`, `source` and
/// `.`.
fn shell_builtins(call: &ProgramCall<'_>) -> Option<Launch> {
    if !call.posix() {
        return None;
    }
    let args = call.args;
    Some(match call.key {
        "eval" => Launch::Script(Shell::Posix, join(args), Source::joined(args)),
        "trap" => trap(args),
        "source" | "." => match sourced(args).first() {
            Some(script) => match script.as_ref() {
                Arg::Known(script) if is_stdin(script) => Launch::Reads(InputReader::Shell),
                Arg::Known(_) => Launch::Itself,
                script => Launch::Script(Shell::Posix, script.clone(), Source::arg(script)),
            },
            None => Launch::Itself,
        },
        _ => return None,
    })
}

/// Returns the package runners, and the packages that run a command.
///
/// Each starts the program it names.
fn package_runners(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall {
        key, unit, args, ..
    } = *call;
    Some(match key {
        // Package runners start the program they name.
        "npx" | "npm" | "pnpm" | "pnpx" | "pnx" | "yarn" | "bunx" | "uvx" | "uv" | "pipx" => {
            runner(key, unit)
        }
        // Runners of a project's environment start the command they name,
        // as `uv run` does.
        "poetry" | "pdm" | "hatch" | "conda" | "mamba" | "micromamba" | "pixi" | "rye"
        | "volta" | "mise" | "pipenv" | "bundle" | "bundler" | "rbenv" | "gem" | "asdf" | "rvm"
        | "rvm-exec" | "chruby-exec" => runner(key, unit),
        // `rvm-shell 3.3 -c 'text'` runs the text in a shell.
        "rvm-shell" if call.not_cmd() => wrappers::rvm_shell(args),
        // `corepack pnpm@9 dlx …` starts the package manager it names.
        "corepack" if packages::corepack_runs(args) => {
            Launch::Replace(Box::new(wrappers::running(unit, key, 0)))
        }
        // Packages that run a command: `shx rm`, `cross-env A=1 cmd`.
        "shx" | "cross-env" => packages::command_runner(key, args).unwrap_or(Launch::Itself),
        // Packages that run shell lines: `concurrently 'cmd' 'cmd'`.
        "cross-env-shell" | "concurrently" | "npm-run-all" | "run-s" | "run-p" => {
            packages::line_runner(key, unit).unwrap_or(Launch::Itself)
        }
        "dx" => runner(key, unit),
        _ => return None,
    })
}

/// Returns the programs that run commands through a shell besides their own work.
///
/// They are archivers, `aria2c`, `mapfile`, `install --strip-program`, `split
/// --filter` and `git`.
fn commands_in_options(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall {
        key, unit, args, ..
    } = *call;
    Some(match key {
        // An archiver that runs commands through a shell besides: `/bin/sh`
        // on a POSIX system, and `cmd` on Windows.
        "tar" | "gtar" | "bsdtar" | "zip" => archiver(key, unit),
        "aria2c" => aria2c(unit),
        "mapfile" | "readarray" if call.not_cmd() => mapfile(args),
        "install" if call.not_cmd() => strip_program(args),
        "split" if call.posix() => split_filter(args),
        "git" => git::launch(args),
        _ => return None,
    })
}

/// Returns the shells and the interpreters.
///
/// They run a script or code given to them, or read it from their input.
fn scripting_programs(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall {
        key, unit, args, ..
    } = *call;
    Some(match key {
        "bun" => bun(unit, InterpreterInput::of(call.input)),
        "deno" => deno(unit, InterpreterInput::of(call.input)),
        // In every shell: a cmd line starts bash and its kin as the others
        // do (`bash -c "rm -rf /"`).
        key if is_shell(key) => shell(key, args, unit.shell),
        // This holds under cmd and PowerShell too. There the code they are
        // given is not read, and that comes back as `unknown`. A line with
        // nothing to run (`python --version`, a bare `python`) reads its input
        // only where it did before. It reads it under any shell but cmd, and
        // anywhere when something is piped into it or a file is redirected onto
        // it.
        key if is_interpreter(key) => {
            interpreter(key, args, call.unit.shell, InterpreterInput::of(call.input))
        }
        _ => return None,
    })
}

/// Returns the shells and commands of Windows that run a script: `cmd`,
/// `powershell` and `Invoke-Expression`.
fn windows_shells(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall { unit, args, .. } = *call;
    let powershell_line = unit.shell == Shell::PowerShell;
    Some(match call.key {
        "cmd" => cmd(args, unit.shell),
        "powershell" | "pwsh" => powershell(args),
        "invoke-expression" if powershell_line && unit.acts.downloaded => Launch::Downloaded,
        "invoke-expression" if powershell_line => match expression_script(args) {
            Some(script) => Launch::Script(Shell::PowerShell, script.clone(), Source::arg(script)),
            None => Launch::Reads(InputReader::Shell),
        },
        _ => return None,
    })
}

/// Returns an editor handed an input, which reads its commands or keys from there.
///
/// The keys are the ones it is typed.
fn editor(call: &ProgramCall<'_>) -> Option<Launch> {
    if !(call.input && crate::programs::editors::EDITORS.contains(&call.key)) {
        return None;
    }
    Some(
        if crate::programs::editors::reads_input(call.unit, call.key) {
            Launch::Reads(InputReader::Interpreter)
        } else {
            Launch::Itself
        },
    )
}

/// Returns the commands that start another program on Windows: `Start-Process`,
/// cmd's `start` and `runas`.
fn windows_starts(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall { unit, args, .. } = *call;
    Some(match call.key {
        "start-process" if unit.shell == Shell::PowerShell => start_process(unit),
        "start" if unit.shell == Shell::Cmd => start(args),
        "runas" => match unit::plain(args).last() {
            Some(program) => Launch::Script(Shell::Cmd, (*program).clone(), Source::arg(program)),
            None => Launch::Itself,
        },
        _ => return None,
    })
}

/// Reads Windows' console hosts and runners, from any shell of Windows.
///
/// They hand the command after their own options on.
fn windows_launchers(call: &ProgramCall<'_>) -> Option<Launch> {
    let ProgramCall {
        key, unit, args, ..
    } = *call;
    Some(match key {
        "conhost" => launchers::conhost(args),
        "wt" => launchers::wt(unit),
        "psexec" | "psexec64" | "paexec" => launchers::psexec(args),
        "nircmd" | "nircmdc" => launchers::nircmd(unit, key),
        "pcalua" => launchers::pcalua(args),
        "rundll32" => launchers::rundll32(args),
        "mshta" => launchers::mshta(args),
        _ => return None,
    })
}

/// Queues, session and display runners, and other programs that run a command.
///
/// The others run it as another user, with other limits, or in a toolbox.
fn session_runners(call: &ProgramCall<'_>) -> Option<Launch> {
    if !call.not_cmd() {
        return None;
    }
    let ProgramCall {
        key, unit, args, ..
    } = *call;
    Some(match key {
        "tsp" => launchers::tsp(args),
        "nq" => launchers::nq(args),
        "dbus-launch" => launchers::dbus_launch(args),
        "dbus-run-session" => launchers::dbus_run_session(args),
        "xvfb-run" => launchers::xvfb_run(args),
        "runuser" => launchers::runuser(args),
        "sg" => launchers::sg(args),
        "setpriv" => launchers::setpriv(args),
        "numactl" => launchers::numactl(args),
        "cgexec" => launchers::cgexec(args),
        "capsh" => launchers::capsh(unit),
        "gosu" | "su-exec" => launchers::as_user(args),
        "chpst" => launchers::chpst(args),
        "setuidgid" | "envuidgid" | "envdir" | "softlimit" | "setlock" | "pgrphack" => {
            launchers::daemontools(key, args)
        }
        "tini" => launchers::tini(args),
        "dumb-init" => launchers::dumb_init(args),
        "flatpak-spawn" => launchers::flatpak_spawn(args),
        "distrobox" | "distrobox-enter" => launchers::distrobox(key, args),
        "toolbox" => launchers::toolbox(args),
        "sshpass" => sshpass(args, unit.shell),
        key if launchers::TERMINALS.contains(&key) => launchers::terminal(args),
        _ => return None,
    })
}

/// Reads `sshpass`, which types a password for the program it runs.
///
/// It may send what it is piped to that program, so the line is read two ways:
/// as `sshpass` itself and as the program. For `ssh`, which sends its input too,
/// the one reading of the program is enough.
fn sshpass(args: &[Arg], shell: Shell) -> Launch {
    let start = sshpass_program(args, shell);
    let program = start.and_then(|start| args.get(start));
    match runs(args, start) {
        Launch::Itself => Launch::Itself,
        ssh if program.and_then(Arg::known) == Some("ssh") => ssh,
        program => Launch::Either(Box::new(Launch::Itself), Box::new(program)),
    }
}

/// Returns where the program that `sshpass` runs starts, past its options.
///
/// The options `-f`, `-d`, `-p` and `-P` take a value. The option `-e` takes a
/// variable's name only in its own word, so it takes the rest of its bundle. A
/// dynamic word that starts as one of these holds its value (`-p"$PW"`).
fn sshpass_program(args: &[Arg], shell: Shell) -> Option<usize> {
    let mut at = 0;
    loop {
        at += after_options_by(args.get(at..)?, |word, _| {
            let bundle = word.get(1..).unwrap_or_default();
            match bundle.find(['e', 'f', 'd', 'p', 'P']) {
                Some(letter) if letter + 1 == bundle.len() && !bundle.ends_with('e') => {
                    WrapperWord::Value
                }
                _ => WrapperWord::Flag,
            }
        })?;
        let holds_its_value = args
            .get(at)
            .and_then(|arg| unknown_start(arg, shell))
            .is_some_and(|start| {
                start.strip_prefix('-').is_some_and(|bundle| {
                    bundle
                        .trim_start_matches('v')
                        .starts_with(['e', 'f', 'd', 'p', 'P'])
                })
            });
        if !holds_its_value {
            return Some(at);
        }
        at += 1;
    }
}

/// Reads `fd`, which runs a command for each file it finds.
fn file_finders(call: &ProgramCall<'_>) -> Option<Launch> {
    matches!(call.key, "fd" | "fdfind").then(|| named_commands::fd(call.unit, call.key))
}

/// Returns `launch` started in the folder the options give.
///
/// It runs the program at `start`.
///
/// That folder is the one the last of the options `names` gives, among the
/// wrapper's own before `start` (`sudo -D DIR`, `--chdir DIR`, `--chdir=DIR`,
/// `-DDIR`). The options that take the next argument are `values`.
pub(super) fn started_in(
    args: &[Arg],
    start: Option<usize>,
    names: &[&str],
    values: &[&str],
    launch: Launch,
) -> Launch {
    let (Launch::Runs(_), Some(start)) = (&launch, start) else {
        return launch;
    };
    let own = args.get(..start).unwrap_or_default();
    let folder = folder_option(own, names, ShortValue::JoinedToo, |text, _| {
        if values.contains(&text) {
            WrapperWord::Value
        } else {
            WrapperWord::Flag
        }
    });
    in_folder(folder, launch)
}

/// Returns the commands `su` runs, each `-c` or `--command`, wherever it stands in the
/// options.
///
/// The util-linux `su` runs the last, and each one is read so that no other can
/// hide behind it. A word that looks like an option is not taken as the value
/// of another one. A `--` does not end the search. Both are the more cautious
/// reading.
fn su(args: &[Arg]) -> Launch {
    let spec = OptionSpec::new()
        .shorts("c")
        .looking_at("gGsw")
        .longs(&["command"])
        .past_dashes();
    let commands = OptionArgs::read(args, spec).values("c", &["command"]);
    each_script(Shell::Posix, commands).unwrap_or(Launch::Itself)
}
