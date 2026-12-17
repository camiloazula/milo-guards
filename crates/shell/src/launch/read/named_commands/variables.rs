//! The variables that name a command or a library a program runs.
//!
//! Examples are `GIT_SSH_COMMAND`, `LD_PRELOAD` and `CARGO_TARGET_*_RUNNER`.

use super::{GEM_EDITOR, RUBY_EDITOR};
use crate::unit::{Arg, Unit};

/// How a program runs the command a variable or an option names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Through {
    /// With a POSIX `sh`, on Windows too: git runs every command through
    /// the `sh` Git for Windows ships, and the POSIX tools ported to
    /// Windows (rsync, less, man) through theirs.
    Posix,
    /// With the system's shell: `sh` on a POSIX line, `cmd` on a Windows
    /// one (PowerShell's or cmd's).
    System,
}

/// What the value of a variable or an option is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Value {
    /// A command line, handed to a shell (`GIT_SSH_COMMAND`, `PAGER`).
    Line,
    /// A program, run by its name with no shell (`GIT_SSH`): read as a line
    /// of that one word.
    Program,
    /// `less`'s input preprocessor: a command line after the `|`, `||` or
    /// `-` that say how less reads its output (`LESSOPEN='|lesspipe %s'`).
    Preprocessor,
}

/// Programs that read the same variables: their names as the guard keys
/// them, the variables with what each value is, and how they run it.
pub(super) type Programs = (
    &'static [&'static str],
    &'static [(&'static str, Value)],
    Through,
);

/// The variables whose value a program runs, by program.
///
/// Each entry holds the program's name as the guard keys it, the variables
/// it reads, and how it runs them. Only the variables a program reads as a
/// command or a program to start are here, from each one's documentation.
/// These are not: one that names a file of settings (`GIT_CONFIG_GLOBAL`), a
/// folder of programs (`GIT_EXEC_PATH`), or the options of the program
/// itself (`LESS`, `TAR_OPTIONS`).
pub(super) const VARIABLES: &[Programs] = &[
    (
        &["git"],
        &[
            ("GIT_SSH_COMMAND", Value::Line),
            ("GIT_SSH", Value::Program),
            ("GIT_PAGER", Value::Line),
            ("PAGER", Value::Line),
            ("GIT_EDITOR", Value::Line),
            ("GIT_SEQUENCE_EDITOR", Value::Line),
            ("VISUAL", Value::Line),
            ("EDITOR", Value::Line),
            ("GIT_EXTERNAL_DIFF", Value::Line),
            ("GIT_ASKPASS", Value::Line),
            ("SSH_ASKPASS", Value::Line),
            ("GIT_PROXY_COMMAND", Value::Line),
        ],
        Through::Posix,
    ),
    (
        &["rsync"],
        &[
            ("RSYNC_RSH", Value::Line),
            ("RSYNC_CONNECT_PROG", Value::Line),
        ],
        Through::Posix,
    ),
    (
        &["less"],
        &[
            ("LESSOPEN", Value::Preprocessor),
            ("LESSCLOSE", Value::Preprocessor),
        ],
        Through::Posix,
    ),
    (
        &["man"],
        &[
            ("MANPAGER", Value::Line),
            ("PAGER", Value::Line),
            ("BROWSER", Value::Line),
        ],
        Through::Posix,
    ),
    (
        &["crontab", "vipw", "vigr"],
        &[("VISUAL", Value::Line), ("EDITOR", Value::Line)],
        Through::Posix,
    ),
    (
        &["visudo", "sudoedit"],
        &[
            ("SUDO_EDITOR", Value::Line),
            ("VISUAL", Value::Line),
            ("EDITOR", Value::Line),
        ],
        Through::Posix,
    ),
    (
        &["systemctl"],
        &[
            ("SYSTEMD_PAGER", Value::Line),
            ("PAGER", Value::Line),
            ("SYSTEMD_EDITOR", Value::Line),
            ("EDITOR", Value::Line),
            ("VISUAL", Value::Line),
        ],
        Through::Posix,
    ),
    (
        &[
            "journalctl",
            "loginctl",
            "busctl",
            "coredumpctl",
            "networkctl",
            "resolvectl",
            "machinectl",
            "localectl",
            "timedatectl",
            "bootctl",
            "homectl",
            "userdbctl",
            "systemd-analyze",
        ],
        &[("SYSTEMD_PAGER", Value::Line), ("PAGER", Value::Line)],
        Through::Posix,
    ),
    (
        &[
            "ssh",
            "slogin",
            "scp",
            "sftp",
            "autossh",
            "ssh-add",
            "ssh-copy-id",
            "sshfs",
        ],
        &[("SSH_ASKPASS", Value::Line)],
        Through::System,
    ),
    (
        &["gh"],
        &[
            ("GH_PAGER", Value::Line),
            ("PAGER", Value::Line),
            ("GH_EDITOR", Value::Line),
            ("VISUAL", Value::Line),
            ("EDITOR", Value::Line),
            ("GH_BROWSER", Value::Line),
            ("BROWSER", Value::Line),
        ],
        Through::System,
    ),
    (
        &["aws"],
        &[("AWS_PAGER", Value::Line), ("PAGER", Value::Line)],
        Through::System,
    ),
    (
        &["kubectl"],
        &[("KUBE_EDITOR", Value::Line), ("EDITOR", Value::Line)],
        Through::System,
    ),
    (
        &["bat"],
        &[("BAT_PAGER", Value::Line), ("PAGER", Value::Line)],
        Through::System,
    ),
    (
        &["svn"],
        &[
            ("SVN_EDITOR", Value::Line),
            ("VISUAL", Value::Line),
            ("EDITOR", Value::Line),
            ("SVN_SSH", Value::Line),
        ],
        Through::System,
    ),
    // The programs `cargo` runs for what it builds:
    // - the compiler and its wrappers
    // - the documentation tool
    // - a program that runs what it built (`CARGO_TARGET_<TRIPLE>_RUNNER`)
    // - the linker (`_LINKER`)
    // - the programs that give it a registry's credentials
    (
        &["cargo"],
        &[
            ("RUSTC", Value::Program),
            ("RUSTC_WRAPPER", Value::Program),
            ("RUSTC_WORKSPACE_WRAPPER", Value::Program),
            ("RUSTDOC", Value::Program),
            ("CARGO_BUILD_RUSTC", Value::Program),
            ("CARGO_BUILD_RUSTC_WRAPPER", Value::Program),
            ("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", Value::Program),
            ("CARGO_BUILD_RUSTDOC", Value::Program),
            ("CARGO_REGISTRY_CREDENTIAL_PROVIDER", Value::Line),
            ("CARGO_REGISTRY_GLOBAL_CREDENTIAL_PROVIDERS", Value::Line),
        ],
        Through::Posix,
    ),
    // The editors Ruby's tools open a file in: the gem `bundle open` and `gem
    // open` open, and the credentials `rails credentials:edit` opens (see
    // [`opens_in_editor`]).
    (
        &[RUBY_EDITOR, GEM_EDITOR],
        &[
            ("BUNDLER_EDITOR", Value::Line),
            ("VISUAL", Value::Line),
            ("EDITOR", Value::Line),
        ],
        Through::Posix,
    ),
    // `gem open` looks at `GEM_EDITOR` before them (`bundle open` does not).
    (
        &[GEM_EDITOR],
        &[("GEM_EDITOR", Value::Line)],
        Through::Posix,
    ),
    (
        &["hg"],
        &[
            ("HGEDITOR", Value::Line),
            ("VISUAL", Value::Line),
            ("EDITOR", Value::Line),
            ("HGMERGE", Value::Line),
            ("PAGER", Value::Line),
        ],
        Through::System,
    ),
];

/// The variables that make every program the line starts load a library
/// first: the dynamic linker's `LD_PRELOAD` and `LD_AUDIT`, and macOS's
/// `DYLD_INSERT_LIBRARIES`. A search path (`LD_LIBRARY_PATH`) is not one.
pub(super) const LIBRARIES: [&str; 3] = ["LD_PRELOAD", "LD_AUDIT", "DYLD_INSERT_LIBRARIES"];

/// The library the line tells the program of `unit` to load first, in one of
/// [`LIBRARIES`]. It is the value as written, or as the line spells it when
/// only known when it runs. An empty value loads none.
pub(crate) fn loaded_library(unit: &Unit) -> Option<String> {
    unit.argument_variables
        .loaded_library()
        .map(|value| value.text().to_string())
}

/// Whether the line giving the variable `name` the value `value` makes the
/// programs it starts load a library first. That is when `name` is one of
/// [`LIBRARIES`], and the value is not empty, or `Arg::Null`.
pub(crate) fn loads_library(name: &str, value: &Arg) -> bool {
    LIBRARIES.contains(&name)
        && !matches!(value, Arg::Null)
        && value.known().is_none_or(|text| !text.trim().is_empty())
}

/// The name of a variable of [`VARIABLES`] that `name` is, written in any
/// case, as Windows reads the names of variables: the one a program reads.
pub(crate) fn command_variable(name: &str) -> Option<&'static str> {
    VARIABLES
        .iter()
        .flat_map(|(_, variables, _)| variables.iter())
        .map(|(variable, _)| *variable)
        .chain(LIBRARIES)
        .find(|variable| variable.eq_ignore_ascii_case(name))
}

/// Whether `name`, as a POSIX shell writes it, is a variable of
/// [`VARIABLES`], or one of cargo's whose name holds a target.
pub(crate) fn is_command_variable(name: &str) -> bool {
    command_variable(name) == Some(name) || cargo_target_variable(name).is_some()
}

/// What the value of `name` is when it is a variable of cargo that names the
/// program of a target by the target's triple. The variable
/// `CARGO_TARGET_<TRIPLE>_RUNNER` runs what cargo built, and
/// `CARGO_TARGET_<TRIPLE>_LINKER` links it.
pub(super) fn cargo_target_variable(name: &str) -> Option<Value> {
    let triple = name.strip_prefix("CARGO_TARGET_")?;
    if triple
        .strip_suffix("_RUNNER")
        .is_some_and(|rest| !rest.is_empty())
    {
        Some(Value::Line)
    } else if triple
        .strip_suffix("_LINKER")
        .is_some_and(|rest| !rest.is_empty())
    {
        Some(Value::Program)
    } else {
        None
    }
}
