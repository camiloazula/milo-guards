//! The programs that run a command in a guest: `wsl`, `lima` and `limactl`.

use super::{
    after_assignments, after_known, cobra_option, folder_option, join, runs, shell_word,
    shell_words, unknown_before, unknown_subcommand, Launch, ShortValue, WrapperWord,
    UNKNOWN_OPTION,
};
use crate::located::Source;
use crate::unit::Arg;
use crate::Shell;

/// The options of `wsl` that take a value.
pub(super) const WSL_VALUES: [&str; 7] = [
    "-d",
    "--distribution",
    "--distribution-id",
    "-u",
    "--user",
    "--cd",
    "--shell-type",
];

/// Reads `wsl`, which runs its words in the Linux shell of a distribution.
///
/// The words are those after its options, or all of them after `--`. A `~`
/// among the options is one, to start in the home directory. `-e`
/// (`--exec`) runs the words after it as a program and its arguments, with
/// no shell. Any other option (`--list`, `--install`, `--shutdown`) manages
/// WSL and runs no command. With no words it opens a shell.
///
/// Windows hands `wsl` one command line, which it passes on to the shell as
/// it is. How the line it is started from turns its arguments into that
/// line is not on the line: an argument with a space may be quoted or not.
/// So both are read and the riskier counts. `wsl pwsh -c "Remove-Item …"`
/// runs `Remove-Item …` as one script, and `wsl 'rm -rf ~'` may run `rm -rf
/// ~`.
///
/// `--cd DIR` starts the shell in `DIR` (see [`in_linux`]): `wsl --cd
/// C:\Windows rm -rf System32` deletes `/mnt/c/Windows/System32`, which is
/// `C:\Windows\System32`.
pub(crate) fn wsl(args: &[Arg]) -> Launch {
    let mut folder = None;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => return in_linux(folder.as_ref(), linux_line(&args[at + 1..])),
            Some("-e" | "--exec") => {
                return match &args[at + 1..] {
                    [] => Launch::Itself,
                    words => in_linux(
                        folder.as_ref(),
                        Launch::Script(Shell::Posix, shell_words(words), Source::NONE),
                    ),
                };
            }
            Some("--cd") => {
                folder = args.get(at + 1).cloned();
                at += 2;
            }
            Some(text) if WSL_VALUES.contains(&text) => at += 2,
            // `wsl ~` starts in the home directory, as `--cd ~` does.
            Some("--system" | "~") => at += 1,
            Some(text) if text.starts_with('-') => return Launch::Itself,
            _ => return in_linux(folder.as_ref(), linux_line(&args[at..])),
        }
    }
    Launch::Itself
}

/// Returns `launch`, started by `wsl --cd` in `folder` when there is one.
///
/// - A Linux path is itself.
/// - `~` is the Linux home.
/// - An absolute Windows path is the folder WSL mounts it at (`C:\Windows` is
///   `/mnt/c/Windows`).
///
/// WSL refuses any other path, but it is read as a Linux path all the same.
pub(super) fn in_linux(folder: Option<&Arg>, launch: Launch) -> Launch {
    let Some(folder) = folder else {
        return launch;
    };
    let folder = match folder.known() {
        Some(text) => Arg::Known(linux_path(text)),
        None => folder.clone(),
    };
    Launch::In(folder, Some(Shell::Posix), Box::new(launch))
}

/// Returns the Linux path WSL reads a `--cd` folder as.
///
/// An absolute Windows path (`C:\Windows`, `C:/Windows`, `C:`) goes under
/// `/mnt/` and its drive letter, with its backslashes as slashes.
pub(super) fn linux_path(text: &str) -> String {
    let mut chars = text.chars();
    if let (Some(letter), Some(':')) = (chars.next(), chars.next()) {
        let rest = chars.as_str();
        if letter.is_ascii_alphabetic() && (rest.is_empty() || rest.starts_with(['\\', '/'])) {
            return format!(
                "/mnt/{}{}",
                letter.to_ascii_lowercase(),
                rest.replace('\\', "/")
            );
        }
    }
    text.to_string()
}

/// Returns the line `wsl` hands its Linux shell, read the two ways [`wsl`] says.
pub(super) fn linux_line(words: &[Arg]) -> Launch {
    if words.is_empty() {
        return Launch::Itself;
    }
    let plain = join(words);
    let quoted = windows_line(words);
    if quoted == plain {
        Launch::Script(Shell::Posix, plain, Source::NONE)
    } else {
        Launch::Either(
            Box::new(Launch::Script(Shell::Posix, quoted, Source::NONE)),
            Box::new(Launch::Script(Shell::Posix, plain, Source::NONE)),
        )
    }
}

/// Returns arguments made into a Windows command line.
///
/// One with a space, or an empty one, goes in double quotes. A double quote in
/// one goes after a backslash.
pub(super) fn windows_line(words: &[Arg]) -> Arg {
    let line = words
        .iter()
        .map(|arg| {
            let text = arg.text().replace('"', "\\\"");
            if text.is_empty() || text.contains(char::is_whitespace) {
                format!("\"{text}\"")
            } else {
                text
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if words.iter().all(|arg| arg.known().is_some()) {
        Arg::Known(line)
    } else {
        Arg::Unknown(line)
    }
}

/// Reads `lima`, which runs its words in the default Lima virtual machine.
///
/// It is a script that hands them all to `limactl shell --instance default`.
/// So `limactl shell`'s options may stand first, a `--` ends them, and the
/// words after them are the command.
pub(crate) fn lima(args: &[Arg]) -> Launch {
    let Ok(start) = after_known(args, 0, limactl_option) else {
        return Launch::Opaque(UNKNOWN_OPTION);
    };
    guest_command(args, &args[..start], start)
}

/// The long options of `limactl` and `limactl shell` that take a value.
pub(super) const LIMACTL_VALUES: &[&str] = &["log-level", "log-format", "shell", "workdir"];

/// The long options of `limactl` and `limactl shell` that take none.
pub(super) const LIMACTL_FLAGS: &[&str] = &[
    "debug",
    "tty",
    "help",
    "version",
    "reconnect",
    "preserve-env",
    "start",
];

/// Returns how many words an option of `limactl` takes (see [`cobra_option`]).
pub(super) fn limactl_option(text: &str) -> Option<usize> {
    cobra_option(text, "", "hv", LIMACTL_VALUES, LIMACTL_FLAGS)
}

/// Reads `limactl shell`, which runs a command in a Lima virtual machine.
///
/// Its form is `limactl shell [OPTIONS] INSTANCE [--] [CMD…]`, and the machine
/// is `INSTANCE`. Without a command it starts the shell. The options end at the
/// instance, and one `--` right after it is taken off. The words after them are
/// the command's.
pub(crate) fn limactl(args: &[Arg]) -> Launch {
    let sub = match after_known(args, 0, limactl_option) {
        Ok(sub) => sub,
        Err(at) => return unknown_before(args, at + 1, &["shell"]),
    };
    match args.get(sub) {
        Some(arg) if arg.known() == Some("shell") => {}
        Some(arg) if arg.known().is_none() => return unknown_subcommand(args, sub + 1, &["shell"]),
        _ => return Launch::Itself,
    }
    let Ok(instance) = after_known(args, sub + 1, limactl_option) else {
        return Launch::Opaque(UNKNOWN_OPTION);
    };
    let mut start = instance + 1;
    if args.get(start).and_then(Arg::known) == Some("--") {
        start += 1;
    }
    guest_command(args, args.get(sub + 1..instance).unwrap_or_default(), start)
}

/// Returns the command `limactl shell` runs from `start`, with its options `own`.
///
/// Lima quotes each word and hands the line to the machine's shell. But it
/// leaves the leading words with a `=` as assignments, their names unquoted.
/// A `NAME=value` sets a variable for the command. A word whose name is not
/// one is shell text, so the line is read as the shell reads it.
///
/// `--workdir DIR` starts the command in `DIR`, a path of the machine.
/// Without it, Lima runs `cd` to the folder the line is in. When that folder
/// is not shared with the machine, it runs `cd` to the home directory. So
/// the command is read from both.
pub(super) fn guest_command(args: &[Arg], own: &[Arg], start: usize) -> Launch {
    let program = after_assignments(args, start);
    let launch = match args.get(program).and_then(Arg::known) {
        Some(text) if text.contains('=') => {
            Launch::Script(Shell::Posix, guest_line(&args[start..]), Source::NONE)
        }
        _ => runs(args, Some(program)),
    };
    if !matches!(launch, Launch::Runs(_) | Launch::Script(..)) {
        return launch;
    }
    let folder = folder_option(own, &["--workdir"], ShortValue::NextWord, |text, _| {
        if limactl_option(text) == Some(2) {
            WrapperWord::Value
        } else {
            WrapperWord::Flag
        }
    });
    match folder {
        Some(folder) => Launch::In(folder, Some(Shell::Posix), Box::new(launch)),
        None => Launch::Either(
            Box::new(launch.clone()),
            Box::new(Launch::In(
                Arg::Known("~".to_string()),
                Some(Shell::Posix),
                Box::new(launch),
            )),
        ),
    }
}

/// Returns the line Lima builds from the words of a command.
///
/// Each leading word with a `=` keeps its name as it is, with its value quoted.
/// Every other word is quoted.
pub(super) fn guest_line(words: &[Arg]) -> Arg {
    let mut assigning = true;
    let line = words
        .iter()
        .map(|arg| {
            let text = arg.text();
            match text.split_once('=') {
                Some((name, value)) if assigning => format!("{name}={}", shell_word(value)),
                _ => {
                    assigning = false;
                    shell_word(text)
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if words.iter().all(|arg| arg.known().is_some()) {
        Arg::Known(line)
    } else {
        Arg::Unknown(line)
    }
}
