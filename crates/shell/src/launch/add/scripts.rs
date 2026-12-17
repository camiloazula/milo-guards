//! The programs that run a script, and how the script is read.
//!
//! fish's commands are read as fish reads them. A script handed to a `sh` is
//! read twice: as bash reads it, and as dash does. [`add_script`] splits the
//! script in its own grammar and adds what it runs.

use milo_guards_core::reasons::UNSEEN_SCRIPT;

use super::alias::define_aliases;
use super::outcomes::unread_script;
use super::wrapper_loop::add_launched;
use crate::launch::read::alias_words::{fish_aliases, unread_alias};
use crate::launch::read::commands::{command_after, fed, is_stdin, Operands};
use crate::launch::read::interpreters;
use crate::launch::read::interpreters::{is_shell, trap_inherited, ShellFamily};
use crate::launch::read::option_readers::runs_users_shell;
use crate::launch::Launch;
use crate::located::Source;
use crate::unit::{Arg, Hidden, ReadingShell, Reads, Split, Unit};
use crate::words::fish_words::Spelling;
use crate::{unit, words::dotglob, words::extended_glob, words::fish_words, Rule, Shell};

/// What fish's own commands make of `key`, which `launch` read as POSIX.
///
/// - `source` and `.` given no file, or `-` after `--` or not, read their
///   input. Given a file after `--`, they run it.
/// - `begin`, `and`, `or` and `not` run the command after the `NAME=value`
///   words they are given.
/// - `eval`, a `trap`'s action and an `alias`'s body are fish code. So they
///   are spelled as the grammar reads them, or the line is unknown.
pub(super) fn fish_launch(key: &str, unit: &Unit, launched: Launch) -> Launch {
    let args = &unit.args;
    match key {
        "source" | "." => {
            let rest = match args.first() {
                Some(Arg::Known(option)) if option == "--" => args.get(1..).unwrap_or_default(),
                _ => args,
            };
            match rest.first() {
                None => Launch::Reads(Reads::Shell),
                Some(Arg::Known(file)) if is_stdin(file) => Launch::Reads(Reads::Shell),
                Some(script) if rest.len() < args.len() && script.known().is_none() => {
                    Launch::Script(Shell::Posix, script.clone(), Source::arg(script))
                }
                Some(_) => launched,
            }
        }
        // fish takes `NAME=value` words before the command after each of
        // them, as bash does after `time`.
        "begin" | "and" | "or" | "not" if !args.is_empty() => {
            command_after(Operands::of(unit, true), 0, false)
        }
        "eval" | "trap" => match launched {
            Launch::Script(Shell::Posix, Arg::Known(text), source) => {
                match fish_words::to_posix(&text) {
                    Spelling::Same => Launch::Script(Shell::Posix, Arg::Known(text), source),
                    Spelling::Other(spelled) => {
                        Launch::Script(Shell::Posix, Arg::Known(spelled), Source::NONE)
                    }
                    Spelling::Unsure => Launch::Unsure(
                        interpreters::UNREAD_FISH,
                        Box::new(Launch::Script(Shell::Posix, Arg::Known(text), source)),
                    ),
                }
            }
            other => other,
        },
        "alias" => fish_alias(args, launched),
        _ => launched,
    }
}

/// What fish's `alias` is read as.
///
/// Each body it defines is fish code, read where the alias is defined (see
/// [`define_aliases`]), the first here to start the read. One that cannot
/// be spelled as the grammar reads it makes the line unknown.
pub(super) fn fish_alias(args: &[Arg], launched: Launch) -> Launch {
    let definitions = fish_aliases(args);
    let Some((_, first)) = definitions.first() else {
        return launched;
    };
    let unsure = definitions
        .iter()
        .any(|(_, body)| fish_words::to_posix(body) == Spelling::Unsure);
    let known = Launch::Script(Shell::Posix, Arg::Known((*first).to_string()), Source::NONE);
    let launch = match unread_alias(args) {
        Some(word) => Launch::Either(Box::new(known), Box::new(Launch::Unread(word.clone()))),
        None => known,
    };
    if unsure {
        Launch::Unsure(interpreters::UNREAD_FISH, Box::new(launch))
    } else {
        launch
    }
}

/// The shell `key` is, when it is csh, tcsh or fish: the shells whose
/// commands the guard reads with the POSIX grammar though they are not POSIX
/// ones.
pub(super) fn foreign_dialect(key: &str) -> Option<ShellFamily> {
    ShellFamily::of(key).filter(|family| {
        matches!(
            family,
            ShellFamily::Csh | ShellFamily::Tcsh | ShellFamily::Fish
        )
    })
}

/// Whether `key` hands the script it is given to `/bin/sh`.
///
/// These do: `sh` and `posh` themselves, `watch`, and the programs that run
/// a line through `sh -c`. Those are `git submodule foreach`, `git rebase
/// -x`, `npx -c`, `npm exec -c`, a package runner's shell mode, and `mise
/// exec -c`. That `sh` is dash on Debian and Ubuntu, which has no `time`
/// word. It is bash on macOS, Fedora, Arch and openSUSE, which keeps it in
/// POSIX mode.
pub(super) fn runs_sh(key: &str) -> bool {
    key.starts_with("posh")
        || ShellFamily::of(key) == Some(ShellFamily::Sh)
        || matches!(
            key,
            "watch" | "git" | "npx" | "npm" | "pnpm" | "pnpx" | "pnx" | "yarn" | "bunx" | "mise"
        )
}

/// `launched`, what the program `key` does, read both ways when it hands a
/// script that names `time` to a `sh` (see [`runs_sh`]). One way is as bash
/// reads it. The other is as dash does, where `time` is the program. A line
/// takes the findings of both. A script that does not name `time` reads the
/// same either way.
pub(super) fn both_readings(key: &str, launched: Launch) -> Launch {
    fn names_time(launch: &Launch) -> bool {
        match launch {
            Launch::Script(_, script, _) | Launch::Elsewhere(_, script, _) => {
                script.text().contains("time")
            }
            Launch::Commands { commands, .. } => commands
                .iter()
                .any(|command| command.text().contains("time")),
            // Both read the same script, each from where it starts.
            Launch::Either(first, _) => names_time(first),
            Launch::In(_, _, inner) | Launch::Unsure(_, inner) => names_time(inner),
            _ => false,
        }
    }
    /// `launch` with each script it runs marked as the second reading.
    fn plain(launch: Launch) -> Launch {
        match launch {
            script @ (Launch::Script(..) | Launch::Elsewhere(..) | Launch::Commands { .. }) => {
                Launch::Plain(Box::new(script))
            }
            Launch::Either(first, second) => {
                Launch::Either(Box::new(plain(*first)), Box::new(plain(*second)))
            }
            Launch::In(folder, shell, inner) => Launch::In(folder, shell, Box::new(plain(*inner))),
            Launch::Unsure(reason, inner) => Launch::Unsure(reason, Box::new(plain(*inner))),
            other => other,
        }
    }
    if runs_sh(key) && names_time(&launched) {
        Launch::Either(Box::new(launched.clone()), Box::new(plain(launched)))
    } else {
        launched
    }
}

/// Add `unit`, read as `script` says it runs (a script a `sh` is given) with
/// its `time` the program, as the second reading of [`both_readings`]. It
/// leaves the wrappers the walk has not used (`wrappers` of them, `used`
/// already off), as each launch that reads `unit` again does.
pub(super) fn add_plain(
    split: &mut Split,
    unit: Unit,
    depth: usize,
    (wrappers, used): (usize, usize),
    script: Launch,
) {
    split.reading_shell.plain_reading = true;
    add_launched(split, unit, depth, wrappers - used, Some(script));
}

/// Which reading of a script a `sh` is given is made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScriptReading {
    /// The first, as bash or any other shell reads it.
    First,
    /// The second, as dash reads it (see [`both_readings`]).
    Second,
}

/// Whether `time` in the script the program `key` runs is the program, not the
/// shell's word.
///
/// It is the program in dash and ash, which have no such word. It is also the
/// program in the second reading (`second`) of what a `sh` is given (see
/// [`both_readings`]). Any other shell has the word. What is not a shell
/// (`eval`, `trap`) runs its script where it stands (`outer`).
pub(super) fn time_is_program(key: &str, outer: bool, reading: ScriptReading) -> bool {
    let second = reading == ScriptReading::Second;
    match ShellFamily::of(key) {
        Some(ShellFamily::Dash) if !key.starts_with("posh") => true,
        Some(ShellFamily::Ash) => true,
        Some(_) => second,
        None if runs_sh(key) => second,
        None => outer,
    }
}

/// Start reading the commands the program `key` runs, and give back what the
/// shell read before was, to put back once they are read. What csh, tcsh and
/// fish are given is read with the POSIX grammar, and is theirs: `setenv` and
/// `set -x` export.
pub(super) fn enter_shell(reading: &mut ReadingShell, key: &str) -> ReadingShell {
    let plain = std::mem::take(&mut reading.plain_reading);
    let outer = *reading;
    if is_shell(key) {
        reading.family = foreign_dialect(key);
        reading.other = reading.family != Some(ShellFamily::Fish);
    } else if runs_users_shell(key) {
        // The user's own shell, which may be fish, whatever shell's code
        // the program is named in.
        reading.family = None;
        reading.other = false;
    }
    reading.plain = time_is_program(
        key,
        outer.plain,
        if plain {
            ScriptReading::Second
        } else {
            ScriptReading::First
        },
    );
    outer
}

/// The script `script` the program `key` runs, as it is read, and the text it
/// was written as when that is not what is read.
///
/// A `trap` action in double quotes is expanded when the trap is set, and its
/// result is read as code when it runs. This is what `eval "…"` does: whatever
/// an expansion holds becomes code. The text around the expansions is still
/// read. A script written as an ANSI-C word (`bash -c $'…'`) is the text it
/// decodes to. That holds where the line is read in a shell that has them
/// (`posix`).
fn script_to_read(
    split: &mut Split,
    key: &str,
    script: Arg,
    posix: bool,
) -> (Arg, Option<Box<str>>) {
    match script {
        Arg::Template {
            text,
            source: written,
            ..
        } if key == "trap" => {
            split.problem(Rule::Unknown, UNSEEN_SCRIPT, Some(&written));
            (Arg::Known(text), Some(written))
        }
        other => match crate::words::brace_expansion::ansi_word(&other) {
            Some(text) if posix && split.reading_shell.ansi_c_words() => (Arg::Known(text), None),
            _ => (other, None),
        },
    }
}

/// What launches a script. It holds the program, the shell it runs the script
/// in, and whether it runs it in a folder the line does not name. It also holds
/// how deep the line is.
#[derive(Clone, Copy)]
pub(super) struct Launching<'a> {
    pub(super) key: &'a str,
    pub(super) shell: Shell,
    pub(super) elsewhere: bool,
    pub(super) depth: usize,
}

/// Add `unit`, a program that runs `script` in `shell`, and what the script
/// runs. Examples are `bash -c '…'`, `eval '…'`, `trap '…' EXIT` and `alias
/// x='…'`. `elsewhere` says it runs it in a folder the line does not name (`git
/// submodule foreach`).
///
/// This is a function of its own, so that what it holds is not on the stack of
/// [`add_launched`]. That matters in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn add_script(
    split: &mut Split,
    unit: Unit,
    launching: Launching<'_>,
    (script, source_of): (Arg, Source),
) {
    let Launching {
        key,
        shell,
        elsewhere,
        depth,
    } = launching;
    let starts = StartOptions::of(&unit, key, shell);
    let stage = unit.stage;
    // A shell handed a file or a pipe on its input hands it on
    // to what its script runs (`cmd /c python < x.py`).
    let hands_input = key != "trap" && fed(&unit);
    let inherited = key == "trap" && trap_inherited(&unit.args);
    let per_item = runs_per_item(&unit, key);
    let posix = unit.shell == Shell::Posix;
    let shell_at = split.output.units.len();
    split.push(unit);
    let (script, source) = script_to_read(split, key, script, posix);
    match script {
        Arg::Known(text) => {
            // A script in a process of its own sets its options for itself.
            // But `eval` and `trap` run in this shell, or in a subshell when
            // they are a stage of a pipeline, which can turn the option on but
            // not off. A `GLOBIGNORE` in front of any is in its environment.
            let outer = split.options.hidden_snapshot();
            if starts.hidden || split.options.scoped_hidden() {
                split.options.hide_for_script();
            }
            if starts.extended {
                split.options.extend_glob();
            }
            // `autocd` too, which an `eval`, a `trap` or an
            // alias turns on for the line, as each runs in
            // this shell.
            let outer_autocd = split.options.autocd.on;
            if starts.autocd {
                split.options.turn_autocd_on();
            }
            // A `trap`'s script runs later: when the line ends,
            // or between its commands. It is a body, judged with
            // the option on if the line ever turns it on, and
            // nothing in it is certain to run before the line's
            // next unit.
            let later = (key == "trap").then(|| {
                split.depth.branches += 1;
                split.depth.bodies += 1;
                split.begin_later()
            });
            // `eval` runs in this shell: a `cd` in it moves the rest
            // of the line. In a pipeline only zsh's last stage
            // does, but as for a `cd` the guard counts any stage.
            // PowerShell's `Invoke-Expression` runs its string in
            // the session, which has one location.
            let here = key == "eval" || key == "invoke-expression";
            split.depth.inherits_input += usize::from(hands_input);
            split.depth.repeats += usize::from(per_item);
            // `git submodule foreach` runs its command in a folder
            // the line does not name; the rest of the line is
            // where it was.
            let outer_dir = elsewhere.then(|| split.dir_snapshot());
            if elsewhere {
                split.move_unknown("the folder it runs in");
            }
            let outer_shell = enter_shell(&mut split.reading_shell, key);
            let mark = here.then(|| split.program_env.variables_mark());
            if key == "alias" {
                define_aliases(split, shell_at, shell, depth);
            } else {
                split.launch(shell_at, source_of);
                unit::script_in(split, &text, shell, depth + 1, here);
                split.placing.launch_done();
            }
            // What it set of the variables programs read stays set.
            if let Some(mark) = mark {
                split.program_env.carry_since(&mark);
            }
            split.reading_shell.restore(outer_shell);
            if let Some(place) = outer_dir {
                split.restore_dir(place);
            }
            split.depth.repeats -= usize::from(per_item);
            split.depth.inherits_input -= usize::from(hands_input);
            // What the script runs, it runs for the shell that started it.
            split.output.nest(
                shell_at..shell_at + 1,
                shell_at + 1..split.output.units.len(),
            );
            if let Some(began) = later {
                split.depth.branches -= 1;
                split.depth.bodies -= 1;
                if let Some(source) = &source {
                    split.output.show_source(began, source);
                }
                split.end_later(began, inherited);
            }
            restore_script_options(split, key, outer, outer_autocd, stage.is_some());
        }
        other => unread_script(split, &other),
    }
}

/// The shell options a shell started with them on turns on for its script.
#[derive(Clone, Copy)]
struct StartOptions {
    /// `bash -O dotglob -c`, `zsh -o globdots -c`: names that start with a
    /// dot match.
    hidden: bool,
    /// `zsh -o extendedglob -c`: zsh's extended patterns.
    extended: bool,
    /// `zsh -o autocd -c`: a command of one word runs as a `cd` to it.
    autocd: bool,
}

impl StartOptions {
    /// The options `unit`, the program `key`, starts its `shell` script with.
    fn of(unit: &Unit, key: &str, shell: Shell) -> Self {
        let is_posix_shell = is_shell(key) && shell == Shell::Posix;
        Self {
            hidden: is_posix_shell && dotglob::starts_with(&unit.args),
            extended: is_posix_shell
                && extended_glob::starts_with(extended_glob::EXTENDED_GLOB, &unit.args),
            autocd: is_posix_shell
                && extended_glob::starts_with(extended_glob::AUTO_CD, &unit.args),
        }
    }
}

/// Whether the script `unit` hands on runs once for each item it reads.
///
/// A script `xargs` or `parallel` hands to a shell runs as a loop body
/// runs: its `$1` and `$@` are a different value each time, only known when
/// it runs.
fn runs_per_item(unit: &Unit, key: &str) -> bool {
    key == "parallel"
        || unit
            .wrappers
            .iter()
            .any(|wrapper| matches!(wrapper.as_str(), "xargs" | "parallel"))
}

/// Put back the shell options a script of `key` changed, once it is read.
///
/// A script in a process of its own sets them for itself. The builtins `eval`
/// and `trap` run in this shell, or in a subshell when `in_pipeline`. That can
/// turn an option on but not off.
fn restore_script_options(
    split: &mut Split,
    key: &str,
    outer: Hidden,
    outer_autocd: bool,
    in_pipeline: bool,
) {
    if !matches!(key, "eval" | "trap" | "alias") {
        split.options.autocd.on = outer_autocd;
    }
    if !matches!(key, "eval" | "trap") {
        split.options.restore_hidden(outer);
    } else if in_pipeline {
        split
            .options
            .restore_hidden(outer.or(split.options.hidden_snapshot()));
    }
}
