//! The programs that run a script: how fish reads what it is given, and how a
//! script handed to a `sh` is read as bash and as dash.

use super::{
    add_launched, aliases, command_after, define_aliases, fed, interpreters, is_shell, is_stdin,
    runs_users_shell, trap_inherited, unread_alias, unread_script, Launch, Operands, ShellFamily,
};
use crate::fish::Spelling;
use crate::located::Source;
use crate::unit::{Arg, Reads, Split, Unit};
use crate::{dotglob, extended, fish, unit, Rule, Shell};

/// What the commands fish is given make of `key`, which `launch` read as
/// POSIX does: `source` and `.` given no file (or `-`, after `--` or not)
/// read their input, and one given a file after `--` runs it; `begin`, `and`,
/// `or` and `not` run the command after the `NAME=value` words they are
/// given; and `eval`, a `trap`'s action and an `alias`'s body are fish code,
/// so they are spelled as the grammar reads them, or the line is unknown.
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
            Launch::Script(Shell::Posix, Arg::Known(text), source) => match fish::to_posix(&text) {
                Spelling::Same => Launch::Script(Shell::Posix, Arg::Known(text), source),
                Spelling::Other(spelled) => {
                    Launch::Script(Shell::Posix, Arg::Known(spelled), Source::NONE)
                }
                Spelling::Unsure => Launch::Unsure(
                    interpreters::UNREAD_FISH,
                    Box::new(Launch::Script(Shell::Posix, Arg::Known(text), source)),
                ),
            },
            other => other,
        },
        "alias" => fish_alias(args, launched),
        _ => launched,
    }
}

/// What fish's `alias` defines: `alias NAME=BODY` and `alias NAME BODY`,
/// after the options `-s` and `--save` and the `--` that ends them. A first
/// word with an `=`, or any number of words but two, is read as the POSIX
/// `alias` reads it, which is more than fish does.
pub(super) fn fish_aliases(args: &[Arg]) -> Vec<(&str, &str)> {
    let mut words = args;
    while let Some((first, rest)) = words.split_first() {
        match first.known() {
            Some("-s" | "--save") => words = rest,
            Some("--") => {
                words = rest;
                break;
            }
            _ => break,
        }
    }
    if let [name, body] = words {
        if let (Some(name), Some(body)) = (name.known(), body.known()) {
            if !name.contains('=') {
                return if name.is_empty() || name.starts_with('-') {
                    Vec::new()
                } else {
                    vec![(name, body)]
                };
            }
        }
    }
    aliases(words)
}

/// What fish's `alias` is read as: each body it defines is fish code, read
/// where the alias is defined (see [`define_aliases`]), the first here to
/// start the read; one that cannot be spelled as the grammar reads it makes
/// the line unknown.
pub(super) fn fish_alias(args: &[Arg], launched: Launch) -> Launch {
    let definitions = fish_aliases(args);
    let Some((_, first)) = definitions.first() else {
        return launched;
    };
    let unsure = definitions
        .iter()
        .any(|(_, body)| fish::to_posix(body) == Spelling::Unsure);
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

/// Whether `key` hands the script it is given to `/bin/sh`: `sh` and `posh`
/// themselves, `watch`, and the programs that run a line through `sh -c`
/// (`git submodule foreach`, `git rebase -x`, `npx -c`, `npm exec -c`, a
/// package runner's shell mode, `mise exec -c`). That `sh` is dash on Debian
/// and Ubuntu, which has no `time` word, and bash on macOS, Fedora, Arch and
/// openSUSE, which keeps it in POSIX mode.
pub(super) fn runs_sh(key: &str) -> bool {
    key.starts_with("posh")
        || ShellFamily::of(key) == Some(ShellFamily::Sh)
        || matches!(
            key,
            "watch" | "git" | "npx" | "npm" | "pnpm" | "pnpx" | "pnx" | "yarn" | "bunx" | "mise"
        )
}

/// `launched`, what the program `key` does, read both ways when it hands a
/// script that names `time` to a `sh` (see [`runs_sh`]): as bash reads it,
/// and as dash does, where `time` is the program. A line takes the findings
/// of both. A script that does not name `time` reads the same either way.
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
    split.plain_reading = true;
    add_launched(split, unit, depth, wrappers - used, Some(script));
}

/// Whether `time` in the script the program `key` runs is the program, not
/// the shell's word: in dash and ash, which have none, and in the second
/// reading (`second`) of what a `sh` is given (see [`both_readings`]). Any
/// other shell has the word, and what is not a shell (`eval`, `trap`) runs
/// its script where it stands (`outer`).
pub(super) fn time_is_program(key: &str, outer: bool, second: bool) -> bool {
    match ShellFamily::of(key) {
        Some(ShellFamily::Dash) if !key.starts_with("posh") => true,
        Some(ShellFamily::Ash) => true,
        Some(_) => second,
        None if runs_sh(key) => second,
        None => outer,
    }
}

/// What the walk knows of the shell whose commands it reads, saved while the
/// commands of a script of another shell are read.
pub(super) struct ReadingShell {
    dialect: Option<ShellFamily>,
    other_shell: bool,
    plain_sh: bool,
}

impl ReadingShell {
    /// Start reading the commands the program `key` runs, and keep what the
    /// shell read before was. What csh, tcsh and fish are given is read with
    /// the POSIX grammar, and is theirs: `setenv` and `set -x` export.
    pub(super) fn enter(split: &mut Split, key: &str) -> Self {
        let plain = std::mem::take(&mut split.plain_reading);
        let outer = Self {
            dialect: split.dialect,
            other_shell: split.other_shell,
            plain_sh: split.plain_sh,
        };
        if is_shell(key) {
            split.dialect = foreign_dialect(key);
            split.other_shell = split.dialect != Some(ShellFamily::Fish);
        } else if runs_users_shell(key) {
            // The user's own shell, which may be fish, whatever shell's code
            // the program is named in.
            split.dialect = None;
            split.other_shell = false;
        }
        split.plain_sh = time_is_program(key, outer.plain_sh, plain);
        outer
    }

    /// Go back to reading the commands of the shell that was kept.
    pub(super) fn restore(self, split: &mut Split) {
        split.dialect = self.dialect;
        split.other_shell = self.other_shell;
        split.plain_sh = self.plain_sh;
    }
}

/// Add `unit`, a program that runs `script` in `shell` (`bash -c '…'`,
/// `eval '…'`, `trap '…' EXIT`, `alias x='…'`), and what the script runs.
/// `elsewhere` says it runs it in a folder the line does not name (`git
/// submodule foreach`). A function of its own, so that what it holds is not
/// on the stack of [`add_launched`] in the deepest walk of a nested line.
#[inline(never)]
pub(super) fn add_script(
    split: &mut Split,
    unit: Unit,
    key: &str,
    shell: Shell,
    (script, source_of): (Arg, Source),
    elsewhere: bool,
    depth: usize,
) {
    // A shell started with the option on (`bash -O dotglob -c`,
    // `zsh -o globdots -c`) runs its script with it on.
    let is_posix_shell = is_shell(key) && shell == Shell::Posix;
    let starts_hidden = is_posix_shell && dotglob::starts_with(&unit.args);
    // And `zsh -o extendedglob -c` with zsh's extended patterns.
    let starts_extended =
        is_posix_shell && extended::starts_with(extended::EXTENDED_GLOB, &unit.args);
    // And `zsh -o autocd -c` with a command of one word run as a
    // `cd` to it.
    let starts_autocd = is_posix_shell && extended::starts_with(extended::AUTO_CD, &unit.args);
    let stage = unit.stage;
    // A shell handed a file or a pipe on its input hands it on
    // to what its script runs (`cmd /c python < x.py`).
    let hands_input = key != "trap" && fed(&unit);
    let inherited = key == "trap" && trap_inherited(&unit.args);
    // A script `xargs` or `parallel` hands to a shell runs once
    // for each item it reads, as a loop body runs: its `$1` and
    // `$@` are a different value each time, only known when it
    // runs.
    let per_item = key == "parallel"
        || unit
            .wrappers
            .iter()
            .any(|wrapper| matches!(wrapper.as_str(), "xargs" | "parallel"));
    let posix = unit.shell == Shell::Posix;
    let shell_at = split.units.len();
    split.push(unit);
    // A `trap` action in double quotes is expanded when the trap
    // is set and its result read as code when it runs, as
    // `eval "…"` does: whatever an expansion holds becomes code.
    // The text around the expansions is still read.
    let mut source = None;
    let script = match script {
        Arg::Template {
            text,
            source: written,
            ..
        } if key == "trap" => {
            split.problem(
                Rule::Unknown,
                "runs a script only known when it runs",
                Some(&written),
            );
            source = Some(written);
            Arg::Known(text)
        }
        // A script written as an ANSI-C word (`bash -c $'…'`) is the text
        // it decodes to, where the line is read in a shell that has them.
        other => match crate::brace::ansi_word(&other) {
            Some(text) if posix && split.ansi_c_words() => Arg::Known(text),
            _ => other,
        },
    };
    match script {
        Arg::Known(text) => {
            // A script in a process of its own sets its options
            // for itself; `eval` and `trap` run in this shell,
            // or in a subshell when they are a stage of a
            // pipeline, which can turn the option on but not
            // off. A `GLOBIGNORE` in front of any is in its
            // environment.
            let outer = split.hidden_snapshot();
            if starts_hidden || split.scoped_hidden() {
                split.hide_for_script();
            }
            if starts_extended {
                split.extend_glob();
            }
            // `autocd` too, which an `eval`, a `trap` or an
            // alias turns on for the line, as each runs in
            // this shell.
            let outer_autocd = split.autocd;
            if starts_autocd {
                split.turn_autocd_on();
            }
            // A `trap`'s script runs later: when the line ends,
            // or between its commands. It is a body, judged with
            // the option on if the line ever turns it on, and
            // nothing in it is certain to run before the line's
            // next unit.
            let later = (key == "trap").then(|| {
                split.branches += 1;
                split.bodies += 1;
                split.begin_later()
            });
            // `eval` runs in this shell: a `cd` in it moves the rest
            // of the line. In a pipeline only zsh's last stage
            // does, but as for a `cd` the guard counts any stage.
            // PowerShell's `Invoke-Expression` runs its string in
            // the session, which has one location.
            let here = key == "eval" || key == "invoke-expression";
            split.inherits_input += usize::from(hands_input);
            split.repeats += usize::from(per_item);
            // `git submodule foreach` runs its command in a folder
            // the line does not name; the rest of the line is
            // where it was.
            let outer_dir = elsewhere.then(|| split.dir_snapshot());
            if elsewhere {
                split.move_unknown("the folder it runs in");
            }
            let outer_shell = ReadingShell::enter(split, key);
            let mark = here.then(|| split.variables_mark());
            if key == "alias" {
                define_aliases(split, shell_at, shell, depth);
            } else {
                split.launch(shell_at, source_of);
                unit::script_in(split, &text, shell, depth + 1, here);
                split.launch_done();
            }
            // What it set of the variables programs read stays set.
            if let Some(mark) = mark {
                split.carry_since(&mark);
            }
            outer_shell.restore(split);
            if let Some(place) = outer_dir {
                split.restore_dir(place);
            }
            split.repeats -= usize::from(per_item);
            split.inherits_input -= usize::from(hands_input);
            // What the script runs, it runs for the shell that started it.
            split.nest(shell_at..shell_at + 1, shell_at + 1..split.units.len());
            if let Some(began) = later {
                split.branches -= 1;
                split.bodies -= 1;
                if let Some(source) = &source {
                    split.show_source(began, source);
                }
                split.end_later(began, inherited);
            }
            if !matches!(key, "eval" | "trap" | "alias") {
                split.autocd = outer_autocd;
            }
            if !matches!(key, "eval" | "trap") {
                split.restore_hidden(outer);
            } else if stage.is_some() {
                split.restore_hidden(outer.or(split.hidden_snapshot()));
            }
        }
        other => unread_script(split, &other),
    }
}
