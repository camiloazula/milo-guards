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
use crate::launch::read::commands::{command_after, fed, is_stdin, CommandPrefixArgs, StartedBy};
use crate::launch::read::interpreters;
use crate::launch::read::interpreters::{is_shell, trap_inherited, ShellFamily};
use crate::launch::read::option_readers::runs_users_shell;
use crate::launch::Launch;
use crate::located::Source;
use crate::unit::{
    ActionCopied, Arg, Began, DotglobFlags, InputReader, ReadingShell, RunsIn, SavedLocation,
    Split, Stage, Unit, VariablesMark,
};
use crate::words::fish_words::Spelling;
use crate::{unit, words::dotglob, words::extended_glob, words::fish_words, Rule, Shell};

/// Returns what fish's own commands make of `key`, which `launch` read as POSIX.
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
                None => Launch::Reads(InputReader::Shell),
                Some(Arg::Known(file)) if is_stdin(file) => Launch::Reads(InputReader::Shell),
                Some(script) if rest.len() < args.len() && script.known().is_none() => {
                    Launch::Script(Shell::Posix, script.clone(), Source::arg(script))
                }
                Some(_) => launched,
            }
        }
        // fish takes `NAME=value` words before the command after each of
        // them, as bash does after `time`.
        "begin" | "and" | "or" | "not" if !args.is_empty() => {
            command_after(CommandPrefixArgs::of_fish(unit), 0, StartedBy::Other)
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

/// Returns what fish's `alias` is read as.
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

/// Returns the shell `key` is, when it is csh, tcsh or fish.
///
/// These are the shells whose commands the guard reads with the POSIX grammar,
/// though they are not POSIX ones.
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

/// Returns `launched`, read both ways when it hands a `sh` a script that names
/// `time`.
///
/// `launched` is what the program `key` does (see [`runs_sh`]). One way is as
/// bash reads it. The other is as dash does, where `time` is the program. A
/// line takes the findings of both. A script that does not name `time` reads
/// the same either way.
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
    /// Returns `launch` with each script it runs marked as the second reading.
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

/// Adds `unit`, read with its `time` as the program.
///
/// It is read as `script` says it runs (a script a `sh` is given). This is the
/// second reading of [`both_readings`]. It leaves the `left` wrappers the walk
/// has not taken off yet, as each launch that reads `unit` again does.
pub(super) fn add_plain(split: &mut Split, unit: Unit, depth: usize, left: usize, script: Launch) {
    split.note_second_reading();
    add_launched(split, unit, depth, left, Some(script));
}

/// Which reading of a script a `sh` is given is made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScriptReading {
    /// The first, as bash or any other shell reads it.
    First,
    /// The second, as dash reads it (see [`both_readings`]).
    Second,
}

/// Whether `time` in the script that the program `key` runs is the program.
///
/// If not, it is the shell's word.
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

/// Starts reading the commands the program `key` runs.
///
/// It gives back what the shell read before was, to put back once they are
/// read. What csh, tcsh and fish are given is read with the POSIX grammar, and
/// is theirs: `setenv` and `set -x` export.
pub(super) fn enter_shell(reading: &mut ReadingShell, key: &str) -> ReadingShell {
    let plain = reading.take_second_reading();
    let outer = *reading;
    if is_shell(key) {
        reading.read_named_shell(foreign_dialect(key));
    } else if runs_users_shell(key) {
        // The user's own shell, which may be fish, whatever shell's code
        // the program is named in.
        reading.read_users_shell();
    }
    reading.set_no_time_word(time_is_program(
        key,
        outer.has_no_time_word(),
        if plain {
            ScriptReading::Second
        } else {
            ScriptReading::First
        },
    ));
    outer
}

/// Returns the script `script` that the program `key` runs, as it is read.
///
/// It also gives the text it was written as, when that is not what is read.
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
            Some(text) if posix && split.reads_ansi_c_words() => (Arg::Known(text), None),
            _ => (other, None),
        },
    }
}

/// What launches a script.
///
/// It holds the program, the shell it runs the script in, and whether it runs
/// it in a folder the line does not name. It also holds how deep the line is.
#[derive(Clone, Copy)]
pub(super) struct Launching<'a> {
    pub(super) key: &'a str,
    pub(super) shell: Shell,
    pub(super) elsewhere: bool,
    pub(super) depth: usize,
}

/// Adds `unit`, a program that runs `script` in `shell`, and what the script
/// runs.
///
/// Examples are `bash -c '…'`, `eval '…'`, `trap '…' EXIT` and `alias x='…'`.
/// `elsewhere` says it runs it in a folder the line does not name (`git
/// submodule foreach`).
///
/// It reads the facts it needs off `unit`, adds `unit`, and then reads the
/// script between [`enter_script`] and [`leave_script`].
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
    let run = ScriptRun::of(&unit, launching);
    let Launching {
        key, shell, depth, ..
    } = launching;
    let posix = unit.shell == Shell::Posix;
    let shell_at = split.next_unit();
    split.push(unit);
    let (script, written) = script_to_read(split, key, script, posix);
    let text = match script {
        Arg::Known(text) => text,
        other => return unread_script(split, &other),
    };
    let outer = enter_script(split, &run);
    if key == "alias" {
        define_aliases(split, shell_at, shell, depth);
    } else {
        split.launch(shell_at, source_of);
        unit::script_in(split, &text, shell, depth + 1, run.runs_in());
        split.launch_done();
    }
    leave_script(split, &run, outer, shell_at, written.as_deref());
}

/// How a program runs the script it is given.
///
/// It is read off its unit before the unit is added.
struct ScriptRun<'a> {
    /// The program, the script's shell, and where it runs the script.
    launching: Launching<'a>,
    /// The shell options it starts the script with.
    starts: StartOptions,
    /// Whether a shell hands its input on to what its script runs.
    ///
    /// The input is a file or a pipe (`cmd /c python < x.py`).
    hands_input: bool,
    /// Whether a subshell may copy a `trap`'s action (see [`trap_inherited`]).
    inherited: ActionCopied,
    /// It runs the script once for each item it reads (see
    /// [`runs_per_item`]).
    per_item: bool,
    /// Where it is in a pipeline, when it is in one.
    stage: Option<Stage>,
}

impl<'a> ScriptRun<'a> {
    /// Returns how the program of `unit` runs its script, as `launching` says.
    fn of(unit: &Unit, launching: Launching<'a>) -> Self {
        let key = launching.key;
        Self {
            launching,
            starts: StartOptions::of(unit, key, launching.shell),
            hands_input: key != "trap" && fed(unit),
            inherited: if key == "trap" && trap_inherited(&unit.args) {
                ActionCopied::BySubshells
            } else {
                ActionCopied::NotCopied
            },
            per_item: runs_per_item(unit, key),
            stage: unit.stage,
        }
    }

    /// Returns where it runs the script.
    ///
    /// When it runs in this shell, a `cd` in it moves the rest of the line.
    ///
    /// `eval` does. In a pipeline only zsh's last stage does, but as for a
    /// `cd` the guard counts any stage. PowerShell's `Invoke-Expression` runs
    /// its string in the session, which has one location.
    fn runs_in(&self) -> RunsIn {
        if matches!(self.launching.key, "eval" | "invoke-expression") {
            RunsIn::ThisShell
        } else {
            RunsIn::OwnProcess
        }
    }
}

/// What the line was before a script is read, to put back after.
struct BeforeScript {
    /// Whether names that start with a dot matched.
    dotglob: DotglobFlags,
    /// Whether `autocd` was on.
    autocd: bool,
    /// Where the body of a `trap`'s action began.
    later: Option<Began>,
    /// The folder the line was in, when the script runs elsewhere.
    dir: Option<SavedLocation>,
    /// The shell the line was read as.
    reading_shell: ReadingShell,
    /// The variables programs read, when the script runs in this shell.
    variables: Option<VariablesMark>,
}

/// Sets the line up to read the script that `run` runs.
///
/// It gives back what to put back once the script is read.
fn enter_script(split: &mut Split, run: &ScriptRun<'_>) -> BeforeScript {
    // A script in a process of its own sets its options for itself. But
    // `eval` and `trap` run in this shell, or in a subshell when they are a
    // stage of a pipeline, which can turn the option on but not off. A
    // `GLOBIGNORE` in front of any is in its environment.
    let dotglob = split.dotglob_snapshot();
    if run.starts.dotglob || split.is_dotglob_scoped() {
        split.turn_dotglob_on_for_script();
    }
    if run.starts.extended {
        split.turn_extended_glob_on();
    }
    // `autocd` too, which an `eval`, a `trap` or an alias turns on for the
    // line, as each runs in this shell.
    let autocd = split.autocd_setting();
    if run.starts.autocd {
        split.turn_autocd_on();
    }
    // A `trap`'s script runs later: when the line ends, or between its
    // commands. It is a body, judged with the option on if the line ever
    // turns it on. Nothing in it is certain to run before the line's next
    // unit.
    let later = (run.launching.key == "trap").then(|| {
        split.enter_branches(1);
        split.enter_bodies(1);
        split.begin_later()
    });
    split.enter_piped_input(usize::from(run.hands_input));
    split.enter_repeats(usize::from(run.per_item));
    // `git submodule foreach` runs its command in a folder the line does not
    // name. The rest of the line is where it was.
    let dir = run.launching.elsewhere.then(|| split.dir_snapshot());
    if run.launching.elsewhere {
        split.move_unknown("the folder it runs in");
    }
    let reading_shell = enter_shell(split.reading_shell_mut(), run.launching.key);
    let variables = (run.runs_in() == RunsIn::ThisShell).then(|| split.variables_mark());
    BeforeScript {
        dotglob,
        autocd,
        later,
        dir,
        reading_shell,
        variables,
    }
}

/// Puts back what [`enter_script`] changed, once the script `run` runs is
/// read.
///
/// The script's units, from `shell_at + 1` on, nest under the shell at
/// `shell_at`. A `trap`'s action may be read as other text than it was
/// written as. Then `written` is the text it was written as.
fn leave_script(
    split: &mut Split,
    run: &ScriptRun<'_>,
    before: BeforeScript,
    shell_at: usize,
    written: Option<&str>,
) {
    // What it set of the variables programs read stays set.
    if let Some(mark) = before.variables {
        split.carry_variables_since(&mark);
    }
    split.restore_reading_shell(before.reading_shell);
    if let Some(place) = before.dir {
        split.restore_dir(place);
    }
    split.leave_repeats(usize::from(run.per_item));
    split.leave_piped_input(usize::from(run.hands_input));
    // What the script runs, it runs for the shell that started it.
    split.nest(shell_at..shell_at + 1, shell_at + 1..split.next_unit());
    if let Some(began) = before.later {
        split.leave_branches(1);
        split.leave_bodies(1);
        if let Some(source) = written {
            split.show_source(began, source);
        }
        split.end_later(began, run.inherited);
    }
    restore_script_options(split, run, before.dotglob, before.autocd);
}

/// The shell options a shell started with them on turns on for its script.
#[derive(Clone, Copy)]
struct StartOptions {
    /// Says whether names that start with a dot match.
    ///
    /// An example is `bash -O dotglob -c` or `zsh -o globdots -c`.
    dotglob: bool,
    /// Says whether zsh's extended patterns are on, as with
    /// `zsh -o extendedglob -c`.
    extended: bool,
    /// Says whether a command of one word runs as a `cd` to it.
    ///
    /// An example is `zsh -o autocd -c`.
    autocd: bool,
}

impl StartOptions {
    /// Returns the options `unit`, the program `key`, starts its `shell` script with.
    fn of(unit: &Unit, key: &str, shell: Shell) -> Self {
        let is_posix_shell = is_shell(key) && shell == Shell::Posix;
        Self {
            dotglob: is_posix_shell && dotglob::starts_with(&unit.args),
            extended: is_posix_shell
                && extended_glob::starts_with(extended_glob::EXTENDED_GLOB, &unit.args),
            autocd: is_posix_shell
                && extended_glob::starts_with(extended_glob::AUTO_CD, &unit.args),
        }
    }
}

/// Whether the script `unit` hands on runs once for each item it reads.
///
/// A script `xargs` or `parallel` hands to a shell runs as a loop body runs.
/// Its `$1` and `$@` are a different value each time, and dynamic.
fn runs_per_item(unit: &Unit, key: &str) -> bool {
    key == "parallel"
        || unit
            .wrappers
            .iter()
            .any(|wrapper| matches!(wrapper.as_str(), "xargs" | "parallel"))
}

/// Puts back the shell options the script of `run` changed, once it is read.
///
/// A script in a process of its own sets them for itself. The builtins `eval`
/// and `trap` run in this shell, or in a subshell when they are a pipeline
/// stage. That can turn an option on but not off.
fn restore_script_options(
    split: &mut Split,
    run: &ScriptRun<'_>,
    outer: DotglobFlags,
    outer_autocd: bool,
) {
    let key = run.launching.key;
    let in_pipeline = run.stage.is_some();
    if !matches!(key, "eval" | "trap" | "alias") {
        split.back_to_autocd(outer_autocd);
    }
    if !matches!(key, "eval" | "trap") {
        split.restore_dotglob(outer);
    } else if in_pipeline {
        split.restore_dotglob(outer.or(split.dotglob_snapshot()));
    }
}
