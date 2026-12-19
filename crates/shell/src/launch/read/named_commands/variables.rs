//! The variables that name a command or a library a program runs.
//!
//! Examples are `GIT_SSH_COMMAND`, `LD_PRELOAD` and `CARGO_TARGET_*_RUNNER`.

use super::{GEM_EDITOR, RUBY_EDITOR};
use crate::unit::{Arg, Unit};

/// How a program runs the command a variable or an option names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Through {
    /// With a POSIX `sh`, on Windows too.
    ///
    /// git runs every command through the `sh` Git for Windows ships. The POSIX
    /// tools ported to Windows (rsync, less, man) run them through theirs.
    Posix,
    /// With the system's shell.
    ///
    /// The system's shell is `sh` on a POSIX line, and `cmd` on a Windows one
    /// (PowerShell's or cmd's).
    System,
}

/// What the value of a variable or an option is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum CommandValueKind {
    /// A command line, handed to a shell (`GIT_SSH_COMMAND`, `PAGER`).
    Line,
    /// A program, run by its name with no shell (`GIT_SSH`).
    ///
    /// It is read as a line of that one word.
    Program,
    /// Marks `less`'s input preprocessor, a command line after a mark.
    ///
    /// The mark is the `|`, `||` or `-` that tells how less reads its output
    /// (`LESSOPEN='|lesspipe %s'`).
    Preprocessor,
}

/// Programs that read the same variables, and how they run each value.
///
/// It holds their names as the guard keys them, the variables with what each
/// value is, and how they run it.
pub(super) type Programs = (
    &'static [&'static str],
    &'static [(&'static str, CommandValueKind)],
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
            ("GIT_SSH_COMMAND", CommandValueKind::Line),
            ("GIT_SSH", CommandValueKind::Program),
            ("GIT_PAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
            ("GIT_EDITOR", CommandValueKind::Line),
            ("GIT_SEQUENCE_EDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
            ("GIT_EXTERNAL_DIFF", CommandValueKind::Line),
            ("GIT_ASKPASS", CommandValueKind::Line),
            ("SSH_ASKPASS", CommandValueKind::Line),
            ("GIT_PROXY_COMMAND", CommandValueKind::Line),
        ],
        Through::Posix,
    ),
    (
        &["rsync"],
        &[
            ("RSYNC_RSH", CommandValueKind::Line),
            ("RSYNC_CONNECT_PROG", CommandValueKind::Line),
        ],
        Through::Posix,
    ),
    (
        &["less"],
        &[
            ("LESSOPEN", CommandValueKind::Preprocessor),
            ("LESSCLOSE", CommandValueKind::Preprocessor),
        ],
        Through::Posix,
    ),
    (
        &["man"],
        &[
            ("MANPAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
            ("BROWSER", CommandValueKind::Line),
        ],
        Through::Posix,
    ),
    (
        &["crontab", "vipw", "vigr"],
        &[
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
        ],
        Through::Posix,
    ),
    (
        &["visudo", "sudoedit"],
        &[
            ("SUDO_EDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
        ],
        Through::Posix,
    ),
    (
        &["systemctl"],
        &[
            ("SYSTEMD_PAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
            ("SYSTEMD_EDITOR", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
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
        &[
            ("SYSTEMD_PAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
        ],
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
        &[("SSH_ASKPASS", CommandValueKind::Line)],
        Through::System,
    ),
    (
        &["gh"],
        &[
            ("GH_PAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
            ("GH_EDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
            ("GH_BROWSER", CommandValueKind::Line),
            ("BROWSER", CommandValueKind::Line),
        ],
        Through::System,
    ),
    (
        &["aws"],
        &[
            ("AWS_PAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
        ],
        Through::System,
    ),
    (
        &["kubectl"],
        &[
            ("KUBE_EDITOR", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
        ],
        Through::System,
    ),
    (
        &["bat"],
        &[
            ("BAT_PAGER", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
        ],
        Through::System,
    ),
    (
        &["svn"],
        &[
            ("SVN_EDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
            ("SVN_SSH", CommandValueKind::Line),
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
            ("RUSTC", CommandValueKind::Program),
            ("RUSTC_WRAPPER", CommandValueKind::Program),
            ("RUSTC_WORKSPACE_WRAPPER", CommandValueKind::Program),
            ("RUSTDOC", CommandValueKind::Program),
            ("CARGO_BUILD_RUSTC", CommandValueKind::Program),
            ("CARGO_BUILD_RUSTC_WRAPPER", CommandValueKind::Program),
            (
                "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
                CommandValueKind::Program,
            ),
            ("CARGO_BUILD_RUSTDOC", CommandValueKind::Program),
            ("CARGO_REGISTRY_CREDENTIAL_PROVIDER", CommandValueKind::Line),
            (
                "CARGO_REGISTRY_GLOBAL_CREDENTIAL_PROVIDERS",
                CommandValueKind::Line,
            ),
        ],
        Through::Posix,
    ),
    // The editors Ruby's tools open a file in: the gem `bundle open` and `gem
    // open` open, and the credentials `rails credentials:edit` opens (see
    // [`opens_in_editor`]).
    (
        &[RUBY_EDITOR, GEM_EDITOR],
        &[
            ("BUNDLER_EDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
        ],
        Through::Posix,
    ),
    // `gem open` looks at `GEM_EDITOR` before them (`bundle open` does not).
    (
        &[GEM_EDITOR],
        &[("GEM_EDITOR", CommandValueKind::Line)],
        Through::Posix,
    ),
    (
        &["hg"],
        &[
            ("HGEDITOR", CommandValueKind::Line),
            ("VISUAL", CommandValueKind::Line),
            ("EDITOR", CommandValueKind::Line),
            ("HGMERGE", CommandValueKind::Line),
            ("PAGER", CommandValueKind::Line),
        ],
        Through::System,
    ),
];

/// The variables that make every program the line starts load a library first.
///
/// They are the dynamic linker's `LD_PRELOAD` and `LD_AUDIT`, and macOS's
/// `DYLD_INSERT_LIBRARIES`. A search path (`LD_LIBRARY_PATH`) is not one.
pub(super) const LIBRARIES: [&str; 3] = ["LD_PRELOAD", "LD_AUDIT", "DYLD_INSERT_LIBRARIES"];

/// Returns the library the line tells the program of `unit` to load first.
///
/// It is set in one of [`LIBRARIES`]. It is the value as written, or as the
/// line spells it when it is dynamic. An empty value loads none.
pub(crate) fn loaded_library(unit: &Unit) -> Option<String> {
    unit.argument_variables
        .loaded_library()
        .map(|value| value.text().to_string())
}

/// Whether setting `name` to `value` makes the line's programs load a library.
///
/// They load it first. It does when `name` is one of [`LIBRARIES`], and the
/// value is not empty, or `Arg::Null`.
pub(crate) fn loads_library(name: &str, value: &Arg) -> bool {
    LIBRARIES.contains(&name)
        && !matches!(value, Arg::Null)
        && value.known().is_none_or(|text| !text.trim().is_empty())
}

/// Returns the variable of [`VARIABLES`] that `name` is, written in any case.
///
/// Windows reads the names of variables so. The answer is the one a program
/// reads.
pub(crate) fn command_variable(name: &str) -> Option<&'static str> {
    VARIABLES
        .iter()
        .flat_map(|(_, variables, _)| variables.iter())
        .map(|(variable, _)| *variable)
        .chain(LIBRARIES)
        .find(|variable| variable.eq_ignore_ascii_case(name))
}

/// Whether `name`, as a POSIX shell writes it, is a command variable.
///
/// It is one when it is in [`VARIABLES`], or one of cargo's whose name holds a
/// target.
pub(crate) fn is_command_variable(name: &str) -> bool {
    command_variable(name) == Some(name) || cargo_target_variable(name).is_some()
}

/// Returns what the value of a cargo variable naming a target's program is.
///
/// The variable names the target by its triple. `CARGO_TARGET_<TRIPLE>_RUNNER`
/// runs what cargo built, and `CARGO_TARGET_<TRIPLE>_LINKER` links it.
pub(super) fn cargo_target_variable(name: &str) -> Option<CommandValueKind> {
    let triple = name.strip_prefix("CARGO_TARGET_")?;
    if triple
        .strip_suffix("_RUNNER")
        .is_some_and(|rest| !rest.is_empty())
    {
        Some(CommandValueKind::Line)
    } else if triple
        .strip_suffix("_LINKER")
        .is_some_and(|rest| !rest.is_empty())
    {
        Some(CommandValueKind::Program)
    } else {
        None
    }
}
