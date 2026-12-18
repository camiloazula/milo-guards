//! Programs that start the command after their own options.
//!
//! On Windows these are the console hosts and remote runners: `conhost`, `wt`,
//! `psexec`, `nircmd`, `pcalua`, `rundll32`'s launchers and `gsudo`. On POSIX
//! systems they are the queues and the session and display runners. They also
//! include the programs that run a command as another user, in other limits or
//! in a toolbox, and the terminal emulators.
//!
//! Each reads the command after its own options. An option the guard does not
//! know may take the word after it. Then where the command starts is not read,
//! and the line is `unreadable`.

use super::option_readers::{after_getopt, getopt_script, getopt_word, join, runs, WrapperWord};
use super::programs::mapped;
use super::tools::{after_known, UNKNOWN_OPTION, UNKNOWN_WORD};
use super::wrappers::{folder_option, in_folder, running, ShortValue};
use crate::launch::Launch;
use crate::located::Source;
use crate::unit::{Arg, Unit};
use crate::Shell;

mod windows;

pub(super) use windows::{conhost, gsudo, mshta, nircmd, pcalua, psexec, rundll32, wt};

/// A launcher's options, by how many words each takes.
///
/// Some take the next word as their value (or their value after `=`), and some
/// take none. A short one may stand in a bundle (`-ab`). There one that takes a
/// value takes the rest of the word, or the next word at its end.
struct LauncherTable {
    values: &'static [&'static str],
    flags: &'static [&'static str],
}

impl LauncherTable {
    /// Returns how many words the option `text` takes, itself among them.
    ///
    /// It is `None` for one the table does not name.
    fn read(&self, text: &str) -> Option<usize> {
        if self.values.contains(&text) {
            return Some(2);
        }
        if self.flags.contains(&text) {
            return Some(1);
        }
        if let Some((name, _)) = text.split_once('=') {
            if name.starts_with("--") && self.values.contains(&name) {
                return Some(1);
            }
        }
        let bundle = text
            .strip_prefix('-')
            .filter(|rest| !rest.starts_with('-'))?;
        for (at, letter) in bundle.char_indices() {
            let short = format!("-{letter}");
            if self.values.contains(&short.as_str()) {
                return Some(if at + letter.len_utf8() == bundle.len() {
                    2
                } else {
                    1
                });
            }
            if !self.flags.contains(&short.as_str()) {
                return None;
            }
        }
        Some(1)
    }

    /// Returns what a launcher runs, given the program after these options.
    ///
    /// The options start at the word at `from`. It is the program, or a command
    /// that is not read past an option the table does not name.
    fn after(&self, args: &[Arg], from: usize) -> Launch {
        match after_known(args, from, |text| self.read(text)) {
            Ok(at) => runs(args, Some(at)),
            Err(_) => Launch::Opaque(UNKNOWN_OPTION),
        }
    }
}

/// Reads task-spooler's `tsp [OPTIONS] COMMAND…`, which queues the command and
/// runs it later.
///
/// The options `-L`, `-D`, `-W` and `-N` take a value. An option that acts on
/// the queue (`-l`, `-t`, `-k`, …) runs no command.
pub(super) fn tsp(args: &[Arg]) -> Launch {
    const ACTS: &str = "KClStcpoisrwkTuUhV";
    const TABLE: LauncherTable = LauncherTable {
        values: &["-L", "-D", "-W", "-N"],
        flags: &["-n", "-E", "-g", "-f", "-m", "-d", "-B", "-z"],
    };
    queued(args, ACTS, &TABLE)
}

/// Returns what a queue of commands runs.
///
/// It runs the command after its options (`table`). It runs none when one of
/// them acts on the queue (a letter of `acts`).
fn queued(args: &[Arg], acts: &str, table: &LauncherTable) -> Launch {
    let acting = |text: &str| {
        let mut letters = text.chars().skip(1);
        text.len() == 2 && letters.next().is_some_and(|letter| acts.contains(letter))
    };
    let options = args.iter().take_while(|arg| {
        arg.known()
            .is_some_and(|text| text.len() > 1 && text.starts_with('-') && text != "--")
    });
    if options.filter_map(Arg::known).any(acting) {
        return Launch::Itself;
    }
    table.after(args, 0)
}

/// Reads `nq [-c] [-q] COMMAND…`, which queues the command.
///
/// `-t` and `-w` run none.
pub(super) fn nq(args: &[Arg]) -> Launch {
    const TABLE: LauncherTable = LauncherTable {
        values: &[],
        flags: &["-c", "-q"],
    };
    queued(args, "tw", &TABLE)
}

/// Reads `dbus-launch [OPTIONS] PROGRAM…`, which starts a session bus and the
/// program.
pub(super) fn dbus_launch(args: &[Arg]) -> Launch {
    LauncherTable {
        values: &["--autolaunch", "--config-file"],
        flags: &[
            "--sh-syntax",
            "--csh-syntax",
            "--auto-syntax",
            "--binary-syntax",
            "--close-stderr",
            "--exit-with-session",
            "--exit-with-x11",
            "--version",
            "--help",
        ],
    }
    .after(args, 0)
}

/// Reads `dbus-run-session [OPTIONS] [--] PROGRAM…`.
///
/// It runs the program on a session bus of its own.
pub(super) fn dbus_run_session(args: &[Arg]) -> Launch {
    LauncherTable {
        values: &["--config-file", "--dbus-daemon"],
        flags: &["--help", "--version"],
    }
    .after(args, 0)
}

/// Reads `xvfb-run [OPTIONS] COMMAND…`, which runs the command on a virtual
/// display.
///
/// Its options are read as `getopt` reads them, up to the command.
pub(super) fn xvfb_run(args: &[Arg]) -> Launch {
    runs(
        args,
        after_getopt(
            args,
            "efnpsw",
            &[
                "error-file",
                "auth-file",
                "server-num",
                "xauth-protocol",
                "server-args",
                "wait",
            ],
        ),
    )
}

/// The options of `runuser` that take a value, and those that take none.
const RUNUSER: LauncherTable = LauncherTable {
    values: &[
        "-u",
        "--user",
        "-g",
        "--group",
        "-G",
        "--supp-group",
        "-s",
        "--shell",
        "-w",
        "--whitelist-environment",
    ],
    flags: &[
        "-",
        "-l",
        "--login",
        "-m",
        "-p",
        "--preserve-environment",
        "-P",
        "--pty",
        "-f",
        "--fast",
    ],
};

/// Reads util-linux's `runuser`.
///
/// `-c CMD` runs a shell line as the user. It may be written `--command`, and
/// stands wherever getopt finds it. With `-u USER`, the command after the
/// options runs as that user, with no shell.
pub(super) fn runuser(args: &[Arg]) -> Launch {
    if let Some(launch) = getopt_script(
        args,
        Some('c'),
        "command",
        "ugGsw",
        &[
            "user",
            "group",
            "supp-group",
            "shell",
            "whitelist-environment",
        ],
        Shell::Posix,
    ) {
        return launch;
    }
    // After `--` the words are the user and what is handed to the shell. The
    // shell runs the line after a `-c` there (`runuser -- root -c CMD`,
    // `runuser root -- -c CMD`).
    if let Some(dash) = args.iter().position(|arg| arg.known() == Some("--")) {
        let after = &args[dash + 1..];
        if let Some(at) = after
            .iter()
            .position(|arg| matches!(arg.known(), Some("-c" | "--command")))
        {
            if let Some(script) = after.get(at + 1) {
                return Launch::Script(Shell::Posix, script.clone(), Source::arg(script));
            }
        }
    }
    let user = args
        .iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .any(|text| text == "-u" || text.starts_with("--user") || text.starts_with("-u"));
    if user {
        RUNUSER.after(args, 0)
    } else {
        Launch::Itself
    }
}

/// Reads `sg [-] GROUP [-c] COMMAND`, which runs a shell line with the group.
///
/// Words a shell reads back as they are make the same words when joined and
/// read again. Such words have no white space, quote, expansion, operator or
/// pattern in them. So they are read as the program and its arguments. That
/// costs no second reading of the rest of the line at every `sg` of a chain
/// of them. Any other word makes the line the shell reads.
pub(super) fn sg(args: &[Arg]) -> Launch {
    let mut at = usize::from(args.first().and_then(Arg::known) == Some("-")) + 1;
    if args.get(at).and_then(Arg::known) == Some("-c") {
        at += 1;
    }
    let plain = |arg: &Arg| {
        arg.known().is_some_and(|text| {
            !text.is_empty()
                && !text.contains(|c: char| {
                    c.is_whitespace() || "'\"\\$`;&|<>()*?[]{}~#!=%".contains(c)
                })
        })
    };
    match args.get(at..) {
        Some(rest) if !rest.is_empty() && rest.iter().all(plain) => runs(args, Some(at)),
        Some(rest) if !rest.is_empty() => {
            Launch::Script(Shell::Posix, join(rest), Source::joined(rest))
        }
        _ => Launch::Itself,
    }
}

/// Reads util-linux's `setpriv [OPTIONS] PROGRAM…`, which runs the program.
///
/// It runs it with the user, groups and privileges its options give.
pub(super) fn setpriv(args: &[Arg]) -> Launch {
    LauncherTable {
        values: &[
            "--ruid",
            "--euid",
            "--reuid",
            "--rgid",
            "--egid",
            "--regid",
            "--groups",
            "--inh-caps",
            "--ambient-caps",
            "--bounding-set",
            "--securebits",
            "--pdeathsig",
            "--selinux-label",
            "--apparmor-profile",
            "--landlock-access",
            "--landlock-rule",
            "--seccomp-filter",
        ],
        flags: &[
            "-d",
            "--dump",
            "--nnp",
            "--no-new-privs",
            "--keep-groups",
            "--clear-groups",
            "--init-groups",
            "--reset-env",
            "--list-caps",
            "-h",
            "--help",
            "-V",
            "--version",
        ],
    }
    .after(args, 0)
}

/// Reads `numactl [OPTIONS] PROGRAM…`.
///
/// It runs the program on the processors and memory its options name.
pub(super) fn numactl(args: &[Arg]) -> Launch {
    LauncherTable {
        values: &[
            "-i",
            "--interleave",
            "-w",
            "--weighted-interleave",
            "-m",
            "--membind",
            "-p",
            "--preferred",
            "-P",
            "--preferred-many",
            "-N",
            "-n",
            "--cpunodebind",
            "-C",
            "--physcpubind",
            "-S",
            "--shm",
            "-f",
            "--file",
            "-L",
            "--length",
            "-o",
            "--offset",
            "-I",
            "--shmid",
            "-M",
            "--shmmode",
        ],
        flags: &[
            "-a",
            "--all",
            "-b",
            "--balancing",
            "-l",
            "--localalloc",
            "-s",
            "--show",
            "-H",
            "--hardware",
            "-V",
            "--verify",
            "-t",
            "--huge",
            "-T",
            "--touch",
            "--strict",
        ],
    }
    .after(args, 0)
}

/// Reads libcgroup's `cgexec [-g CONTROLLERS:PATH] [--sticky] PROGRAM…`.
pub(super) fn cgexec(args: &[Arg]) -> Launch {
    LauncherTable {
        values: &["-g"],
        flags: &["--sticky", "-h"],
    }
    .after(args, 0)
}

/// Returns what `capsh [OPTIONS] [-- ARGS…]` runs.
///
/// Its options are each one word (`--caps=…`, `--user=…`). The words after `--`
/// are handed to bash, or to the shell `--shell=` names (`capsh -- -c 'cmd'`
/// runs `bash -c 'cmd'`). A `==` runs capsh again with the words after it.
pub(super) fn capsh(unit: &Unit) -> Launch {
    let args = &unit.args;
    let mut shell = "/bin/bash".to_string();
    for (at, arg) in args.iter().enumerate() {
        let Some(text) = arg.known() else {
            if arg.text().starts_with("--") && arg.text().contains('=') {
                continue;
            }
            return Launch::Opaque(UNKNOWN_WORD);
        };
        let program = match text {
            "--" => shell.clone(),
            "==" => "capsh".to_string(),
            _ => {
                if let Some(value) = text.strip_prefix("--shell=") {
                    value.clone_into(&mut shell);
                }
                if text.starts_with("--") {
                    continue;
                }
                return Launch::Itself;
            }
        };
        let mut run = running(unit, "capsh", at);
        run.program = Arg::Known(program);
        return Launch::Replace(Box::new(run));
    }
    Launch::Itself
}

/// Reads `gosu USER PROGRAM…` and `su-exec USER PROGRAM…`, which run the
/// program as the user.
pub(super) fn as_user(args: &[Arg]) -> Launch {
    match args.first().and_then(Arg::known) {
        Some(first) if first.starts_with('-') => Launch::Itself,
        _ => runs(args, Some(1)),
    }
}

/// Reads runit's `chpst [OPTIONS] PROGRAM…`, whose options read as `getopt`
/// reads them.
///
/// With `-C DIR` it starts the program in `DIR`. With `-/ ROOT` it starts it in
/// a file system rooted at `ROOT`, so a path it names may be any folder.
pub(super) fn chpst(args: &[Arg]) -> Launch {
    const VALUED: &str = "uUbe/CnlLmdopfcrt";
    let start = after_getopt(args, VALUED, &[]);
    let program = runs(args, start);
    let own = args.get(..start.unwrap_or(args.len())).unwrap_or_default();
    let folder = folder_option(own, &["-C"], ShortValue::JoinedToo, |text, _| {
        getopt_word(text, VALUED, &[])
    });
    let rooted = own
        .iter()
        .filter_map(Arg::known)
        .any(|text| text.starts_with("-/"));
    let program = in_folder(folder, program);
    if rooted {
        mapped(program)
    } else {
        program
    }
}

/// Reads daemontools' and runit's programs that run the program after a word
/// of their own:
///
/// - `setuidgid USER`
/// - `envuidgid USER`
/// - `envdir DIR`, whose files set its environment
/// - `softlimit [OPTIONS]`
/// - `setlock [-nNxX] FILE`
/// - `pgrphack`
pub(super) fn daemontools(key: &str, args: &[Arg]) -> Launch {
    match key {
        "setuidgid" | "envuidgid" | "envdir" => runs(args, Some(1)),
        "softlimit" => runs(args, after_getopt(args, "acdflmoprst", &[])),
        "setlock" => runs(args, after_getopt(args, "", &[]).map(|file| file + 1)),
        _ => runs(args, Some(0)),
    }
}

/// Reads `tini [OPTIONS] [--] PROGRAM…`, an init for containers.
///
/// `-p` and `-e` take a value.
pub(super) fn tini(args: &[Arg]) -> Launch {
    runs(args, after_getopt(args, "pe", &[]))
}

/// Reads `dumb-init [OPTIONS] PROGRAM…`, an init for containers.
pub(super) fn dumb_init(args: &[Arg]) -> Launch {
    LauncherTable {
        values: &["-r", "--rewrite"],
        flags: &[
            "-c",
            "--single-child",
            "-v",
            "--verbose",
            "-V",
            "--version",
            "-h",
            "--help",
        ],
    }
    .after(args, 0)
}

/// Reads `flatpak-spawn [OPTIONS] PROGRAM…`, which runs the program in a
/// sandbox.
///
/// With `--host` it runs it outside the sandbox it is in. It runs in the folder
/// `--directory` names.
pub(super) fn flatpak_spawn(args: &[Arg]) -> Launch {
    const TABLE: LauncherTable = LauncherTable {
        values: &[
            "--forward-fd",
            "--env",
            "--unset-env",
            "--sandbox-expose",
            "--sandbox-expose-ro",
            "--sandbox-expose-path",
            "--sandbox-expose-path-ro",
            "--sandbox-flag",
            "--app-path",
            "--usr-path",
            "--directory",
        ],
        flags: &[
            "--host",
            "--clear-env",
            "--watch-bus",
            "--expose-pids",
            "--share-pids",
            "--latest-version",
            "--no-network",
            "--sandbox",
            "--verbose",
            "-v",
            "--help",
            "-h",
        ],
    };
    let program = TABLE.after(args, 0);
    let Launch::Runs(start) = program else {
        return program;
    };
    let folder = folder_option(
        &args[..start],
        &["--directory"],
        ShortValue::NextWord,
        |text, _| {
            if TABLE.read(text) == Some(2) {
                WrapperWord::Value
            } else {
                WrapperWord::Flag
            }
        },
    );
    in_folder(folder, program)
}

/// Reads `distrobox enter [OPTIONS] [NAME] -- COMMAND…`.
///
/// It runs a command in a container.
///
/// `distrobox-enter` is the same, and `-e` or `--exec` may stand for the `--`.
/// The container shares the home directory. Without a command it opens a shell
/// there.
pub(super) fn distrobox(key: &str, args: &[Arg]) -> Launch {
    let from = usize::from(key == "distrobox");
    if key == "distrobox" && args.first().and_then(Arg::known) != Some("enter") {
        return Launch::Itself;
    }
    args.iter()
        .skip(from)
        .position(|arg| matches!(arg.known(), Some("--" | "-e" | "--exec")))
        .map_or(Launch::Itself, |at| runs(args, Some(from + at + 1)))
}

/// Reads `toolbox [OPTIONS] run [OPTIONS] COMMAND…`, which runs the command in
/// a container.
///
/// The container shares the home directory.
pub(super) fn toolbox(args: &[Arg]) -> Launch {
    const GLOBAL: LauncherTable = LauncherTable {
        values: &["--log-level"],
        flags: &["-y", "--assumeyes", "--log-podman", "-v", "--verbose"],
    };
    const RUN: LauncherTable = LauncherTable {
        values: &[
            "-c",
            "--container",
            "-d",
            "--distro",
            "-r",
            "--release",
            "--preserve-fds",
        ],
        flags: &[],
    };
    let Ok(at) = after_known(args, 0, |text| GLOBAL.read(text)) else {
        return Launch::Opaque(UNKNOWN_OPTION);
    };
    if args.get(at).and_then(Arg::known) != Some("run") {
        return Launch::Itself;
    }
    RUN.after(args, at + 1)
}

/// The terminal emulators.
///
/// Each runs the command a few options name, in a window of its own.
pub(super) const TERMINALS: [&str; 25] = [
    "xterm",
    "uxterm",
    "urxvt",
    "urxvtc",
    "rxvt",
    "rxvt-unicode",
    "st",
    "alacritty",
    "konsole",
    "gnome-terminal",
    "mate-terminal",
    "xfce4-terminal",
    "terminator",
    "tilix",
    "lxterminal",
    "sakura",
    "qterminal",
    "terminology",
    "x-terminal-emulator",
    "kgx",
    "ptyxis",
    "cool-retro-term",
    "guake",
    "eterm",
    "aterm",
];

/// Returns what a terminal emulator runs.
///
/// - The words after `-x`, `--execute` or `--` run as a program and its
///   arguments.
/// - After `-e`, `--command`, `--exec` or `--execute-command`, the same, or
///   the word after it as a command line. Terminals differ: xterm and
///   alacritty take the words, gnome-terminal and xfce4-terminal a line. So
///   both are judged.
/// - The line joined to one of those (`--command='…'`).
pub(super) fn terminal(args: &[Arg]) -> Launch {
    for (at, arg) in args.iter().enumerate() {
        let Some(text) = arg.known() else { continue };
        match text {
            "-x" | "--execute" | "--" => return runs(args, Some(at + 1)),
            "-e" | "--command" | "--exec" | "--execute-command" => {
                return match args.get(at + 1) {
                    Some(next) => Launch::Either(
                        Box::new(Launch::Runs(at + 1)),
                        Box::new(Launch::Script(
                            Shell::Posix,
                            next.clone(),
                            Source::arg(next),
                        )),
                    ),
                    None => Launch::Itself,
                };
            }
            _ => {}
        }
        let joined = [
            "--command=",
            "--execute=",
            "--exec=",
            "--execute-command=",
            "-e=",
        ]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix));
        if let Some(line) = joined {
            return Launch::Script(
                Shell::Posix,
                Arg::Known(line.to_string()),
                Source::part(arg, line),
            );
        }
    }
    Launch::Itself
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_reads_bundles_and_joined_values() {
        let table = LauncherTable {
            values: &["-u", "--user"],
            flags: &["-l", "-p"],
        };
        assert_eq!(table.read("-u"), Some(2));
        assert_eq!(table.read("-lu"), Some(2));
        assert_eq!(table.read("-ubob"), Some(1));
        assert_eq!(table.read("-lp"), Some(1));
        assert_eq!(table.read("--user=bob"), Some(1));
        assert_eq!(table.read("-x"), None);
        assert_eq!(table.read("--other"), None);
    }
}
