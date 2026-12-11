//! What each program does with the rest of its arguments: the `launch` that
//! reads a program's word and the unit a wrapper hands the program it runs.

use super::{
    after_getopt, after_options, after_options_by, aliases, archiver, aria2c, bun, bwrap, cmd,
    command_after, coproc, deno, emulated, env, expression_script, faketime, folder_option, fzf,
    getopt, git, in_folder, interpreter, interpreters, is_interpreter, is_shell, is_stdin, join,
    launchers, man_commands, mapfile, named, nix, opens_group, option_value, packages, parallel,
    powershell, proot, rsh, runner, runs, shell, sourced, split_filter, start, start_process,
    strip_program, sudo, tmux, tools, trap, unread_alias, wrappers, xargs, Launch, Operands, Word,
    BODY, COMPOUND, MULTI_CALL, RUN0_VALUES, SUDO_VALUES,
};
use crate::located::Source;
use crate::unit::{has_flag, Arg, Reads, Unit};
use crate::{unit, Shell};
use std::rc::Rc;

/// What a wrapper hands the program it runs, besides its arguments.
pub(super) enum Hands {
    Nothing,
    /// Its input, after the arguments (`xargs rm`).
    After,
    /// Its input, in each argument holding this text (`xargs -I{} rm {}`).
    Where(String),
}

/// The unit a wrapper named `key` runs: the program at `start`, handed what
/// `hands` says.
pub(super) fn inner(unit: Unit, key: String, start: usize, hands: &Hands) -> Unit {
    let mut lookalikes = unit.lookalikes_after(start);
    // A `time` written quoted or escaped is the program, wherever it stands,
    // and so is the one a program `time` runs.
    let plain_time = unit.lookalike(start) || unit.plain_time;
    let Unit {
        shell,
        args,
        mut wrappers,
        stage,
        stdin,
        startup,
        depth,
        names,
        place,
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
    match hands {
        Hands::Where(replace) => {
            for arg in &mut args {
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
    wrappers.push(key);
    Unit {
        shell,
        program,
        args,
        lookalikes,
        plain_time,
        bare_exec: false,
        wrappers,
        stage,
        reads: Reads::Nothing,
        stdin,
        dir: None,
        elsewhere: Vec::new(),
        stayed: Vec::new(),
        adrift: false,
        rerun: Rc::default(),
        hidden: false,
        startup,
        repeated: false,
        downloaded: false,
        relocates: false,
        called: false,
        followed: false,
        autocd: false,
        aliased: false,
        listings: Vec::new(),
        unread_item: false,
        listed: Vec::new(),
        joined: Vec::new(),
        argument_variables: unit::Noted::default(),
        depth,
        names,
        place,
        words,
        spelled: false,
    }
}

/// What the program `key` of `unit` runs, if it runs another. `input` is
/// whether the program is handed an input of its own: a pipe, a file, or
/// what the shell whose script runs it was handed (see [`fed`]).
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(super) fn launch(key: &str, unit: &Unit, input: bool, fish: bool) -> Launch {
    let args = &unit.args;
    // The Unix tools below run from a POSIX shell or from PowerShell (which
    // runs them on Linux and macOS), never from cmd.
    let not_cmd = unit.shell != Shell::Cmd;
    // `rails`, `rake`, `spring rails`, `ruby bin/rails`: what they run, and the
    // template `LOCATION` of the environment names.
    match interpreters::rails_or_rake(key, args) {
        Some(Err(word)) => return Launch::Unread(word.clone()),
        Some(Ok((rails, rest))) => {
            let launch = if rails {
                interpreters::rails(rest)
            } else {
                interpreters::rake(rest)
            };
            // Every value `LOCATION` is given may be the template, the
            // riskiest of them counts (a download, then any other).
            let values = unit.argument_variables.ruby_values();
            let (over, over_other) = unit.argument_variables.ruby_overflow();
            let past = Arg::Unknown("variables set past what is read".to_string());
            let mut template = None;
            for location in values
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("LOCATION"))
                .map(|(_, value)| *value)
                .chain((over || over_other).then_some(&past))
            {
                if let Some(found) = interpreters::template_from(rest, Some(location)) {
                    if matches!(found, Launch::Downloaded) {
                        template = Some(found);
                        break;
                    }
                    template.get_or_insert(found);
                }
            }
            // What the arguments run first, or else the environment's.
            return match (&launch, template) {
                (Launch::Itself | Launch::Reads(_), Some(template)) => template,
                _ => launch,
            };
        }
        None => {}
    }
    match key {
        // `sudo -D DIR` (`--chdir`) starts the command in `DIR`.
        "sudo" => sudo(args),
        "doas" | "pkexec" => runs(args, after_options(args, SUDO_VALUES)),
        "gsudo" => launchers::gsudo(args),
        // systemd's own `sudo`, and a command started as a transient unit.
        "run0" if not_cmd => {
            let start = after_options(args, RUN0_VALUES);
            started_in(
                args,
                start,
                &["-D", "--chdir"],
                RUN0_VALUES,
                runs(args, start),
            )
        }
        "systemd-run" if not_cmd => runs(
            args,
            after_options(
                args,
                &[
                    "-u",
                    "-p",
                    "-E",
                    "-M",
                    "-H",
                    "--unit",
                    "--property",
                    "--setenv",
                    "--machine",
                    "--host",
                    "--description",
                    "--slice",
                    "--uid",
                    "--gid",
                    "--nice",
                    "--working-directory",
                    "--on-active",
                    "--on-boot",
                    "--on-startup",
                    "--on-unit-active",
                    "--on-unit-inactive",
                    "--on-calendar",
                    "--timer-property",
                    "--path-property",
                    "--socket-property",
                    "--service-type",
                ],
            ),
        ),
        // `rsync -e CMD` runs CMD here to reach the other side.
        "rsync" if not_cmd => rsh(args).map_or(Launch::Itself, |command| {
            Launch::Script(Shell::Posix, command, Source::NONE)
        }),
        // zsh's `emulate MODE -c ARG` runs ARG in that mode.
        "emulate" if not_cmd => emulated(args).map_or(Launch::Itself, |script| {
            Launch::Script(Shell::Posix, script, Source::NONE)
        }),
        "su" => option_value(args, "-c", "--command").map_or(Launch::Itself, |script| {
            Launch::Script(Shell::Posix, script, Source::NONE)
        }),
        // Git for Windows ships `env.exe`: cmd and PowerShell run it as a
        // wrapper too.
        "env" => env(unit),
        "nice" if not_cmd => runs(args, after_options(args, &["-n", "--adjustment"])),
        "ionice" if not_cmd => runs(
            args,
            after_options(args, &["-c", "-n", "-p", "-t", "--class", "--classdata"]),
        ),
        // Git Bash's `winpty` runs the program after its options in a
        // console of its own.
        "nohup" | "builtin" | "unbuffer" | "setsid" | "winpty" if not_cmd => {
            runs(args, after_options(args, &[]))
        }
        // bash's and zsh's `time` times a whole command, which may be a
        // group or a negation the grammar does not read after it (`time {
        // cmd; }`, `time ! cmd`, `time X=1 cmd`).
        "time" if not_cmd => {
            let start = after_options_by(args, |text, next| {
                getopt(text, next, &tools::TIME_OPTIONS).0
            });
            match start {
                Some(start) if unit.shell == Shell::Posix => {
                    command_after(Operands::of(unit, fish), start, false)
                }
                start => runs(args, start),
            }
        }
        // Homebrew's name for GNU `time`, a program and never a shell's
        // word: it runs the program after its options.
        "gtime" if not_cmd => runs(
            args,
            after_options_by(args, |text, next| {
                getopt(text, next, &tools::TIME_OPTIONS).0
            }),
        ),
        "timeout" | "gtimeout" if not_cmd => runs(
            args,
            after_options(args, &["-s", "-k", "--signal", "--kill-after"])
                .map(|duration| duration + 1),
        ),
        "stdbuf" if not_cmd => runs(args, after_options(args, &["-i", "-o", "-e"])),
        "caffeinate" if not_cmd => runs(args, after_options(args, &["-t", "-w"])),
        "chroot" if not_cmd => runs(args, after_options(args, &[]).map(|root| root + 1)),
        "exec" if unit.shell == Shell::Posix => runs(args, after_getopt(args, "a", &[])),
        "command" if unit.shell == Shell::Posix => {
            if has_flag(args, Some('v'), None) || has_flag(args, Some('V'), None) {
                Launch::Itself
            } else {
                runs(args, after_options(args, &[]))
            }
        }
        "xargs" if not_cmd => xargs(args),
        "parallel" if not_cmd => parallel::parallel(args, input),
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
        // `alias f='cat .env'`: a call of `f` runs the value, read as a
        // script where it is defined, as a function's body is; each
        // `NAME=VALUE` is read apart where the script is.
        // A word only known when it runs (`alias x="$CMD"`) may define any
        // alias with any value, so a later call of it runs a script the
        // guard does not see: the definition is that script. The aliases it
        // defines in full are read as well, so a call of one is judged by
        // what it runs.
        "alias" if unit.shell == Shell::Posix => {
            let known = aliases(args).first().map_or(Launch::Itself, |(_, value)| {
                Launch::Script(Shell::Posix, Arg::Known((*value).to_string()), Source::NONE)
            });
            match (unread_alias(args), known) {
                (Some(word), Launch::Itself) => Launch::Unread(word.clone()),
                (Some(word), known) => {
                    Launch::Either(Box::new(known), Box::new(Launch::Unread(word.clone())))
                }
                (None, known) => known,
            }
        }
        // `busybox rm …` runs its applet: the applet is the program. So
        // does `toybox`.
        "busybox" | "toybox" if not_cmd => runs(args, after_options(args, &[])),
        // `xtables-nft-multi iptables -F` runs the firewall program it names,
        // as busybox runs its applet.
        key if not_cmd && MULTI_CALL.contains(&key) => runs(args, Some(0)),
        // fish chains commands with `; and cmd`, `; or cmd` and `not cmd`;
        // read with the POSIX grammar, the word is the program and the
        // command its arguments. A POSIX program with one of these names is
        // rare enough to read the same way.
        "and" | "or" | "not" if unit.shell == Shell::Posix => runs(args, Some(0)),
        // zsh's precommand modifiers `noglob`, `nocorrect` and `-` take no
        // options: the next word is the program (`noglob -- rm` runs a
        // program named `--`). A POSIX program of one of these names is rare
        // enough to read the same way.
        // zsh reads `nocorrect` as part of the command, which takes its
        // assignments after it too (`nocorrect NAME=v cmd`).
        "nocorrect" if unit.shell == Shell::Posix => {
            command_after(Operands::of(unit, fish), 0, false)
        }
        "noglob" | "-" if unit.shell == Shell::Posix => runs(args, Some(0)),
        // `coproc` starts a command in the background. A simple command
        // takes no name (`coproc NAME cmd` runs a program called `NAME`),
        // a group may: `coproc { cmd; }`, `coproc NAME { cmd; }`. The
        // grammar has no `coproc`, so a group reads as the word `{` and the
        // commands after it, and what comes after is judged as it is.
        "coproc" if unit.shell == Shell::Posix => coproc(Operands::of(unit, fish)),
        // The grammar does not read a group or a negation after a word that
        // starts a command of its own (`time`, `!`, `coproc`, zsh's
        // `repeat`): `{` and `!` are then programs, and the command after
        // them is what runs (`! { cmd; }`).
        key if unit.shell == Shell::Posix && (key == "!" || opens_group(key)) => {
            command_after(Operands::of(unit, fish), 0, false)
        }
        // zsh's `repeat N` runs the command or group after the count N
        // times, or the list between `do` and `done`.
        "repeat" if unit.shell == Shell::Posix => match args.first() {
            Some(_) => command_after(Operands::of(unit, fish), 1, true),
            None => Launch::Itself,
        },
        // A loop, a conditional or a function the grammar cut into pieces
        // (`! for …; do …; done`, `time if …`), its body behind the program
        // `do` or `then`.
        key if unit.shell == Shell::Posix && COMPOUND.contains(&key) => {
            Launch::Opaque("starts a compound command that cannot be read")
        }
        // The body of a loop or a conditional the grammar cut off from the
        // words that open it: zsh's `repeat 3; do cmd; done` (zsh skips the
        // separators after the count), or a loop after `time` or `!`. A
        // line the shell runs never has a program of these names.
        key if unit.shell == Shell::Posix && BODY.contains(&key) => {
            Launch::Opaque("runs the body of a loop or a conditional that cannot be read")
        }
        // A `{` stuck to a word (`! {rm -rf ~;}`): zsh runs a group, the
        // grammar reads a program of that name.
        key if unit.shell == Shell::Posix && key.starts_with('{') => {
            Launch::Opaque("starts a group whose commands cannot be read")
        }
        "flock" if not_cmd => tools::flock(args),
        // `cargo $X` may be any command of cargo's, or a program it finds.
        "cargo" => tools::cargo(args),
        "taskset" if not_cmd => runs(
            args,
            after_options(args, &["-c", "--cpu-list"]).map(|mask| mask + 1),
        ),
        "chrt" if not_cmd => runs(
            args,
            after_options(
                args,
                &[
                    "-T",
                    "--sched-runtime",
                    "-P",
                    "--sched-period",
                    "-D",
                    "--sched-deadline",
                ],
            )
            .map(|prio| prio + 1),
        ),
        "setarch" | "arch" if not_cmd => runs(args, after_options(args, &[])),
        "unshare" if not_cmd => runs(
            args,
            after_options(
                args,
                &[
                    "--map-user",
                    "--map-group",
                    "-S",
                    "--setuid",
                    "-G",
                    "--setgid",
                    "--wd",
                    "--propagation",
                ],
            ),
        ),
        "prlimit" if not_cmd => runs(args, after_options(args, &[])),
        // `nsenter -t 1 -a cmd` runs `cmd` in the init process's namespaces.
        "nsenter" if not_cmd => tools::nsenter(args),
        // Sandboxes and fakers that run the program after their options:
        // firejail's options are written with `=`, fakeroot's take a value
        // apart.
        "firejail" if not_cmd => runs(args, after_options(args, &[])),
        "fakeroot" if not_cmd => runs(
            args,
            after_options(args, &["-l", "--lib", "--faked", "-s", "-i", "-b"]),
        ),
        "faketime" if not_cmd => faketime(args),
        // bubblewrap and proot run the program in a file system they map, so
        // a path it names may be any folder of the machine.
        "bwrap" if not_cmd => bwrap(args),
        "proot" if not_cmd => proot(args),
        // `entr cmd` runs `cmd` each time a file changes; `-s` hands its first
        // argument to a shell.
        "entr" if not_cmd => match after_options(args, &[]) {
            Some(start) if has_flag(args, Some('s'), None) => {
                args.get(start).map_or(Launch::Itself, |script| {
                    Launch::Script(Shell::Posix, script.clone(), Source::arg(script))
                })
            }
            start => runs(args, start),
        },
        // `man -P CMD` and fzf's `--preview CMD` hand a command to a shell.
        "man" if not_cmd => man_commands(args)
            .into_iter()
            .map(|command| Launch::Script(Shell::Posix, command, Source::NONE))
            .reduce(|first, second| Launch::Either(Box::new(first), Box::new(second)))
            .unwrap_or(Launch::Itself),
        "fzf" if not_cmd => fzf(args),
        "xcrun" if not_cmd => runs(
            args,
            after_options(args, &["--sdk", "-sdk", "--toolchain", "-toolchain"]),
        ),
        "screen" if not_cmd => runs(
            args,
            after_options(args, &["-S", "-p", "-t", "-c", "-s", "-e", "-T"]),
        ),
        "tmux" if not_cmd => tmux(args),
        // `at`/`batch` run the commands piped into them through a shell.
        "at" | "batch" if not_cmd => Launch::Reads(Reads::Shell),
        "watch" if not_cmd => {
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
        "eval" if unit.shell == Shell::Posix => {
            Launch::Script(Shell::Posix, join(args), Source::joined(args))
        }
        "trap" if unit.shell == Shell::Posix => trap(args),
        "source" | "." if unit.shell == Shell::Posix => match sourced(args).first() {
            Some(script) => match script.as_ref() {
                Arg::Known(script) if is_stdin(script) => Launch::Reads(Reads::Shell),
                Arg::Known(_) => Launch::Itself,
                script => Launch::Script(Shell::Posix, script.clone(), Source::arg(script)),
            },
            None => Launch::Itself,
        },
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
        "rvm-shell" if not_cmd => wrappers::rvm_shell(args),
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
        // An archiver that runs commands through a shell besides: `/bin/sh`
        // on a POSIX system, and `cmd` on Windows.
        "tar" | "gtar" | "bsdtar" | "zip" => archiver(key, unit),
        "aria2c" => aria2c(unit),
        "mapfile" | "readarray" if not_cmd => mapfile(&unit.args),
        "install" if not_cmd => strip_program(&unit.args),
        "split" if unit.shell == Shell::Posix => split_filter(args),
        "git" => git::launch(args),
        "bun" => bun(unit, input),
        "deno" => deno(unit, input),
        // In every shell: a cmd line starts bash and its kin as the others
        // do (`bash -c "rm -rf /"`).
        key if is_shell(key) => shell(key, args, unit.shell),
        // Also under cmd and PowerShell: the code they are given is not
        // read there, which comes back as `unknown`. A line with nothing to
        // run (`python --version`, a bare `python`) reads its input only
        // where it did before: under any but cmd, and anywhere when
        // something is piped into it or a file is redirected onto it.
        key if is_interpreter(key) => interpreter(key, args, not_cmd, input),
        "cmd" => cmd(args, unit.shell),
        "powershell" | "pwsh" => powershell(args),
        "invoke-expression" if unit.shell == Shell::PowerShell && unit.downloaded => {
            Launch::Downloaded
        }
        "invoke-expression" if unit.shell == Shell::PowerShell => match expression_script(args) {
            Some(script) => Launch::Script(Shell::PowerShell, script.clone(), Source::arg(script)),
            None => Launch::Reads(Reads::Shell),
        },
        // An editor handed an input reads its commands, or the keys it is
        // typed, from there.
        key if input && crate::detect::EDITORS.contains(&key) => {
            if crate::detect::editor_reads_input(unit, key) {
                Launch::Reads(Reads::Interpreter)
            } else {
                Launch::Itself
            }
        }
        "start-process" if unit.shell == Shell::PowerShell => start_process(unit),
        "start" if unit.shell == Shell::Cmd => start(args),
        "runas" => match unit::plain(args).last() {
            Some(program) => Launch::Script(Shell::Cmd, (*program).clone(), Source::arg(program)),
            None => Launch::Itself,
        },
        // Windows' console hosts and runners hand the command after their
        // own options on, from any shell of Windows.
        "conhost" => launchers::conhost(args),
        "wt" => launchers::wt(unit),
        "psexec" | "psexec64" | "paexec" => launchers::psexec(args),
        "nircmd" | "nircmdc" => launchers::nircmd(unit, key),
        "pcalua" => launchers::pcalua(args),
        "rundll32" => launchers::rundll32(args),
        "mshta" => launchers::mshta(args),
        // Queues, session and display runners, and the programs that run a
        // command as another user, with other limits or in a toolbox.
        "tsp" if not_cmd => launchers::tsp(args),
        "nq" if not_cmd => launchers::nq(args),
        "dbus-launch" if not_cmd => launchers::dbus_launch(args),
        "dbus-run-session" if not_cmd => launchers::dbus_run_session(args),
        "xvfb-run" if not_cmd => launchers::xvfb_run(args),
        "runuser" if not_cmd => launchers::runuser(args),
        "sg" if not_cmd => launchers::sg(args),
        "setpriv" if not_cmd => launchers::setpriv(args),
        "numactl" if not_cmd => launchers::numactl(args),
        "cgexec" if not_cmd => launchers::cgexec(args),
        "capsh" if not_cmd => launchers::capsh(unit),
        "gosu" | "su-exec" if not_cmd => launchers::as_user(args),
        "chpst" if not_cmd => launchers::chpst(args),
        "setuidgid" | "envuidgid" | "envdir" | "softlimit" | "setlock" | "pgrphack" if not_cmd => {
            launchers::daemontools(key, args)
        }
        "tini" if not_cmd => launchers::tini(args),
        "dumb-init" if not_cmd => launchers::dumb_init(args),
        "flatpak-spawn" if not_cmd => launchers::flatpak_spawn(args),
        "distrobox" | "distrobox-enter" if not_cmd => launchers::distrobox(key, args),
        "toolbox" if not_cmd => launchers::toolbox(args),
        key if not_cmd && launchers::TERMINALS.contains(&key) => launchers::terminal(args),
        "fd" | "fdfind" => named::fd(unit, key),
        _ => Launch::Itself,
    }
}

/// `launch`, which runs the program at `start`, started in the folder the
/// last of the options `names` among the wrapper's own, before `start`,
/// gives (`sudo -D DIR`, `--chdir DIR`, `--chdir=DIR`, `-DDIR`); `values`
/// are the options that take the next argument.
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
    let folder = folder_option(own, names, true, |text, _| {
        if values.contains(&text) {
            Word::Value
        } else {
            Word::Flag
        }
    });
    in_folder(folder, launch)
}
