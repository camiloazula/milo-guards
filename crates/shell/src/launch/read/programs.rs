//! Programs that run a command or script named in an option or an operand.
//!
//! They are `aria2c`, `install --strip-program`, `mapfile`, `faketime`,
//! `bwrap`, `proot`, `man` and `fzf`.

use super::families::started_in;
use super::option_readers::{after_options, after_options_by, each_script, runs, WrapperWord};
use crate::launch::Launch;
use crate::powershell::Params;
use crate::unit::{Arg, Unit};
use crate::unit::{OptionArgs, OptionSpec};
use crate::{unit, Shell};

/// Returns the script of an expression option, if one is given.
///
/// `aria2c` runs itself alone, or with the programs its hook options run, such
/// as `--on-download-complete`.
///
/// Each is run with the download's number and files as its arguments, which are
/// dynamic.
#[inline(never)]
/// Returns the string of code `Invoke-Expression` runs.
///
/// It is its `-Command`, or the first word that is no parameter's.
pub(crate) fn expression_script(args: &[Arg]) -> Option<&Arg> {
    let params = Params::read(args);
    params
        .values(&["command"])
        .first()
        .or(params.positional.first())
        .copied()
}

pub(super) fn aria2c(unit: &Unit) -> Launch {
    let hooks = crate::programs::downloaders::aria2c_hooks(&unit.args);
    if hooks.is_empty() {
        return Launch::Itself;
    }
    let posix = unit.shell == Shell::Posix;
    let commands = hooks
        .into_iter()
        .map(|hook| match hook.known() {
            // The program is one word, whatever it holds.
            Some(text) if posix => Arg::Known(format!(
                "'{}' \"$ARIA2C_ARGS\"",
                text.replace('\'', "'\\''")
            )),
            Some(text) if !text.contains(['"', '%', '!']) => {
                Arg::Known(format!("\"{text}\" %ARIA2C_ARGS%"))
            }
            _ => Arg::Unknown(hook.text().to_string()),
        })
        .collect();
    Launch::Commands {
        shell: if posix { Shell::Posix } else { Shell::Cmd },
        commands,
        moves: false,
    }
}

/// Reads `install -s --strip-program=PROG`, which runs the program on each
/// file.
///
/// It runs the program on each file it copies, with the file as its argument,
/// which is dynamic. A long option may be any start of its name (see
/// [`crate::programs::gnu_long_options`]).
#[inline(never)]
pub(super) fn strip_program(args: &[Arg]) -> Launch {
    let programs = unit::option_values(args, "", &["strip-program"], "gmoSt");
    if programs.is_empty() {
        return Launch::Itself;
    }
    Launch::Commands {
        shell: Shell::Posix,
        commands: programs
            .into_iter()
            .map(|program| match program.known() {
                // The program is one word, whatever it holds.
                Some(text) => Arg::Known(format!(
                    "'{}' \"$INSTALL_ARGS\"",
                    text.replace('\'', "'\\''")
                )),
                None => Arg::Unknown(program.text().to_string()),
            })
            .collect(),
        moves: false,
    }
}

/// Reads `mapfile -C CALLBACK` (`readarray`), which runs the callback as a
/// command.
///
/// bash evaluates the callback each time it has read as many lines as `-c`
/// says. Its arguments are the index of the next element and the line, which
/// are dynamic. The options are read as bash reads them. A letter that takes a
/// value (`d n O s u C c`) takes the rest of its word or the next one.
#[inline(never)]
pub(super) fn mapfile(args: &[Arg]) -> Launch {
    let mut commands = Vec::new();
    let mut at = 0;
    while let Some(text) = args.get(at).and_then(Arg::known) {
        if text == "--" || !text.starts_with('-') || text.len() < 2 {
            break;
        }
        at += 1;
        for (place, letter) in text.char_indices().skip(1) {
            if !"dnOsuCc".contains(letter) {
                continue;
            }
            let rest = &text[place + letter.len_utf8()..];
            let value = if rest.is_empty() {
                at += 1;
                args.get(at - 1)
            } else {
                None
            };
            if letter == 'C' {
                commands.push(match (value, rest) {
                    (Some(value), _) => value.clone(),
                    (None, rest) => Arg::Known(rest.to_string()),
                });
            }
            break;
        }
    }
    if commands.is_empty() {
        return Launch::Itself;
    }
    Launch::Commands {
        shell: Shell::Posix,
        commands: commands
            .into_iter()
            .map(|callback| match callback.known() {
                Some(text) => Arg::Known(format!("{text} \"$MAPFILE_ARGS\"")),
                None => Arg::Unknown(callback.text().to_string()),
            })
            .collect(),
        moves: false,
    }
}

/// Returns what an archiver does that may also run commands through a shell.
///
/// It runs itself alone, or with the commands its arguments give.
#[inline(never)]
pub(super) fn archiver(key: &str, unit: &Unit) -> Launch {
    let crate::programs::archives::ArchiverCommands { commands, moves } =
        crate::programs::archives::commands(key, &unit.args, unit.shell);
    if commands.is_empty() {
        Launch::Itself
    } else {
        Launch::Commands {
            shell: if unit.shell == Shell::Posix {
                Shell::Posix
            } else {
                Shell::Cmd
            },
            commands,
            moves,
        }
    }
}

/// Reads `faketime [OPTIONS] TIME PROGRAM…`, which runs the program after the
/// time it fakes.
///
/// The time may start with a dash (`-15d`). `--date-prog PROG` runs `PROG` as
/// well, to read the time.
pub(super) fn faketime(args: &[Arg]) -> Launch {
    let start = after_options_by(args, |text, _| match text {
        "--date-prog" => WrapperWord::Value,
        "-m" | "-f" | "--exclude-monotonic" | "--disable-shm" => WrapperWord::Flag,
        _ => WrapperWord::Operand,
    })
    .map(|time| time + 1);
    let program = runs(args, start);
    let date_prog = args
        .iter()
        .position(|arg| arg.known() == Some("--date-prog"))
        .filter(|at| at + 1 < args.len());
    match date_prog {
        Some(at) => Launch::Either(Box::new(program), Box::new(Launch::Runs(at + 1))),
        None => program,
    }
}

/// Returns what a bubblewrap or proot run is read as.
///
/// It is the program it starts, judged as written, and unreadable as well.
/// A bind or another root makes a path it names stand for any folder
/// (`bwrap --bind ~/.ssh /x cat /x/id_rsa`).
pub(super) fn mapped(program: Launch) -> Launch {
    let unread = Launch::Opaque("runs a command in a file system it maps");
    match program {
        Launch::Itself => unread,
        program => Launch::Either(Box::new(program), Box::new(unread)),
    }
}

/// The options of `bwrap` that take one value.
const BWRAP_ONE: [&str; 33] = [
    "--args",
    "--argv0",
    "--userns",
    "--userns2",
    "--pidns",
    "--uid",
    "--gid",
    "--hostname",
    "--chdir",
    "--unsetenv",
    "--lock-file",
    "--sync-fd",
    "--remount-ro",
    "--overlay-src",
    "--tmp-overlay",
    "--ro-overlay",
    "--exec-label",
    "--file-label",
    "--proc",
    "--dev",
    "--tmpfs",
    "--mqueue",
    "--dir",
    "--seccomp",
    "--add-seccomp-fd",
    "--block-fd",
    "--userns-block-fd",
    "--info-fd",
    "--json-status-fd",
    "--cap-add",
    "--cap-drop",
    "--perms",
    "--size",
];

/// The options of `bwrap` that take two values.
const BWRAP_TWO: [&str; 14] = [
    "--setenv",
    "--bind",
    "--bind-try",
    "--dev-bind",
    "--dev-bind-try",
    "--ro-bind",
    "--ro-bind-try",
    "--bind-fd",
    "--ro-bind-fd",
    "--file",
    "--bind-data",
    "--ro-bind-data",
    "--symlink",
    "--chmod",
];

/// Reads `bwrap [OPTIONS] PROGRAM…`, which runs the program after bwrap's
/// options.
///
/// Its options take none, one, two or three values. Past one it does not know,
/// where the program starts is not read.
pub(super) fn bwrap(args: &[Arg]) -> Launch {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            return Launch::Opaque("runs a command in a file system it maps");
        };
        at += match text {
            "--" => return mapped(runs(args, Some(at + 1))),
            _ if !text.starts_with("--") => return mapped(runs(args, Some(at))),
            _ if BWRAP_ONE.contains(&text) => 2,
            _ if BWRAP_TWO.contains(&text) => 3,
            "--overlay" => 4,
            _ if text.starts_with("--unshare-")
                || text.starts_with("--share-")
                || matches!(
                    text,
                    "--disable-userns"
                        | "--assert-userns-disabled"
                        | "--clearenv"
                        | "--new-session"
                        | "--die-with-parent"
                        | "--as-pid-1"
                        | "--level-prefix"
                ) =>
            {
                1
            }
            _ => return Launch::Opaque("runs a command in a file system it maps"),
        };
    }
    mapped(Launch::Itself)
}

/// Reads `proot [OPTIONS] PROGRAM…`, which runs the program in the file system
/// proot maps.
///
/// A root (`-r`, `-R`, `-S`) or a bind (`-b`, `-m`) maps the file system the
/// program sees. Without one it is the same. `-w DIR` starts the program in
/// `DIR`.
pub(super) fn proot(args: &[Arg]) -> Launch {
    const VALUES: [&str; 20] = [
        "-r",
        "--rootfs",
        "-b",
        "--bind",
        "-m",
        "--mount",
        "-q",
        "--qemu",
        "-w",
        "--pwd",
        "--cwd",
        "-k",
        "--kernel-release",
        "-i",
        "--change-id",
        "-p",
        "--port",
        "-v",
        "-R",
        "-S",
    ];
    const MAPS: [&str; 8] = [
        "-r", "--rootfs", "-b", "--bind", "-m", "--mount", "-R", "-S",
    ];
    let start = after_options(args, &VALUES);
    let program = started_in(
        args,
        start,
        &["-w", "--pwd", "--cwd"],
        &VALUES,
        runs(args, start),
    );
    let maps = args
        .iter()
        .take(start.unwrap_or(args.len()))
        .filter_map(Arg::known)
        .any(|text| {
            MAPS.iter().any(|map| {
                text == *map
                    || text
                        .strip_prefix(map)
                        .is_some_and(|rest| rest.starts_with('=') || !map.starts_with("--"))
            })
        });
    if maps {
        mapped(program)
    } else {
        program
    }
}

/// Returns the commands `man` is told to run, which it hands to a shell.
///
/// They are the pager (`-P CMD`, `-PCMD`, `--pager=CMD`) and the browser
/// (`-HCMD`, `--html=CMD`). Its short options are read as getopt reads them, in
/// a bundle (`-aP CMD`). An option that takes a value takes the rest of the
/// word, or the next word when the rest is empty. `-H` takes only what is
/// attached. A dynamic word may be any of them.
pub(super) fn man_commands(args: &[Arg]) -> Vec<Arg> {
    /// The short options of man-db that take a value.
    const VALUED: &str = "CRLmMSepPrE";
    let mut commands = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            if arg.text().starts_with('-') {
                commands.push(arg.clone());
            }
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            match long.split_once('=') {
                Some(("pager" | "html", value)) => commands.push(Arg::Known(value.to_string())),
                None if long == "pager" => commands.extend(iter.next().cloned()),
                _ => {}
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-') else {
            continue;
        };
        for (at, option) in bundle.char_indices() {
            let rest = &bundle[at + option.len_utf8()..];
            if option == 'H' {
                if !rest.is_empty() {
                    commands.push(Arg::Known(rest.to_string()));
                }
                break;
            }
            if VALUED.contains(option) {
                let value = if rest.is_empty() {
                    iter.next().cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                if option == 'P' {
                    commands.extend(value);
                }
                break;
            }
        }
    }
    commands
}

/// Reads `fzf --preview CMD`, which runs `CMD` through a shell for each line it
/// shows.
///
/// A key binding may run any command (`--bind 'enter:execute(…)'`), which is
/// not read.
pub(super) fn fzf(args: &[Arg]) -> Launch {
    let binds = args.iter().filter_map(Arg::known).any(|text| {
        text == "--bind" || text.starts_with("--bind=") || text.starts_with("--listen")
    });
    if binds {
        return Launch::Opaque("runs the commands its key bindings name");
    }
    each_script(Shell::Posix, preview_commands(args)).unwrap_or(Launch::Itself)
}

/// Returns the script zsh's `emulate` runs.
///
/// It is the word after its `-c`, alone or among its other flags (`-c`, `-Lc`,
/// `-LRc`). It is found past the value of each `-o` and `+o`. It is `None` when
/// there is none.
pub(super) fn emulated(args: &[Arg]) -> Option<Arg> {
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let Some(text) = arg.known() else {
            continue;
        };
        let Some(flags) = text
            .strip_prefix(['-', '+'])
            .filter(|_| !text.starts_with("--"))
        else {
            continue;
        };
        if flags.ends_with('o') {
            words.next();
        } else if text.starts_with('-') && flags.contains('c') {
            return words.next().cloned();
        }
    }
    None
}

/// Returns the commands `fzf` runs for each line: each `--preview`.
///
/// The option may stand anywhere among the options, also past a `--`. It may
/// also be dynamic. Each is read, as a later one replaces an earlier one.
fn preview_commands(args: &[Arg]) -> Vec<Arg> {
    let spec = OptionSpec::new().longs(&["preview"]).past_dashes();
    OptionArgs::read(args, spec).values("", &["preview"])
}
