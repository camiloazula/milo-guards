//! The rules about code a line runs that it does not show.
//!
//! That code is git's own commands and config, awk, expect, `AppleScript`
//! and compiled .NET.

use super::Checker;
use crate::unit::{Arg, Unit};
use crate::{Rule, Shell};

mod awk;
mod git_commands;
mod git_config;
mod git_hooks;
mod git_repository;
mod git_work_tree;

impl Checker<'_> {
    /// Judges git, and code run through awk, expect, `AppleScript` or .NET.
    #[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
    pub(super) fn judge_git_and_embedded_code(&mut self, unit: &Unit, key: &str) {
        let shell = unit.shell;
        match key {
            // Git.
            "git" => {
                self.judge_git(unit);
                self.judge_git_work_tree(unit);
            }
            // The programs git runs and is run as, by the name of a file
            // (`git-upload-pack`, `git-receive-pack`), read the same config.
            key if key.starts_with("git-") => {
                self.judge_git_config_files(unit);
                self.judge_git_repository(unit, &[], &[]);
                self.judge_git_exec_path(unit, &[]);
            }

            // Code the guard does not read.
            "add-type" => self.add_finding(Rule::Unknown, "compiles and loads code", None),
            "expect" if shell == Shell::Posix => {
                self.add_finding(
                    Rule::Unknown,
                    "runs expect code the guard does not read",
                    None,
                );
            }
            "awk" | "gawk" | "mawk" | "nawk" => self.judge_awk(unit),
            // Programs that install a git hook, which runs code at every
            // later commit, or rewrite the config of one.
            "pre-commit" | "prek" => self.judge_pre_commit(unit, &unit.args),
            // `python3 -m pre_commit install` is `pre-commit install`.
            key if crate::launch::is_python(key) => {
                let args = unit.args.as_slice();
                let module = args.iter().position(|arg| arg.known() == Some("-m"));
                if let Some(at) =
                    module.filter(|at| args.get(at + 1).and_then(Arg::known) == Some("pre_commit"))
                {
                    self.judge_pre_commit(unit, &args[at + 2..]);
                }
            }
            "husky" => self.judge_husky(unit),
            "lefthook" => {
                let installs = unit
                    .args
                    .iter()
                    .find_map(|arg| arg.known().filter(|text| !text.starts_with('-')))
                    .is_some_and(|sub| matches!(sub, "install" | "add"));
                if installs {
                    self.judge_hook_install(unit, ".git/hooks");
                }
            }
            "simple-git-hooks" => {
                let help = unit
                    .args
                    .iter()
                    .filter_map(Arg::known)
                    .any(|text| matches!(text, "-h" | "--help" | "-v" | "--version"));
                if !help {
                    self.judge_hook_install(unit, ".git/hooks");
                }
            }
            // A function of a library rundll32 runs is native code. The ones
            // that start a program are taken as launchers (`launch`), and a
            // function known to do nothing else is let through.
            "rundll32" if !rundll32_harmless(&unit.args) => {
                self.add_finding(Rule::Unknown, "runs code from a library", unit.args.first());
            }
            // `pcalua -a x.dll` loads a library and runs its code.
            "pcalua" => {
                let args = unit.args.as_slice();
                let program = args
                    .iter()
                    .position(|arg| {
                        arg.known()
                            .is_some_and(|text| text.eq_ignore_ascii_case("-a"))
                    })
                    .and_then(|at| args.get(at + 1));
                if program
                    .and_then(Arg::known)
                    .is_some_and(|text| text.to_ascii_lowercase().ends_with(".dll"))
                {
                    self.add_finding(Rule::Unknown, "runs code from a library", program);
                }
            }
            // NirSoft's nircmd does what its own commands say: some change the
            // registry, delete a file, or shut the computer down.
            "nircmd" | "nircmdc" => self.judge_nircmd(unit),
            // `fc` runs again, or edits and runs, commands of the shell's
            // history, which the line does not show; `fc -l` lists them.
            // PowerShell's `Invoke-History` (`r`, `ihy`) runs one again.
            // zsh's and ksh's `r` is `fc -e -`. A program named by a path or
            // with an extension (`fc.exe`, Windows' file compare) is no
            // builtin.
            "fc" | "r"
                if shell == Shell::Posix
                    && unit.program.known() == Some(key)
                    && (key == "r" || !fc_lists(&unit.args)) =>
            {
                self.add_finding(
                    Rule::Unknown,
                    "runs commands from the shell's history",
                    None,
                );
            }
            // `history -w FILE` and `-a FILE` write the history to the file.
            "history" if shell == Shell::Posix => {
                let args = unit.args.as_slice();
                let writes = args.iter().filter_map(Arg::known).any(|text| {
                    text.strip_prefix('-').is_some_and(|bundle| {
                        !bundle.starts_with('-') && bundle.contains(['w', 'a'])
                    })
                });
                if writes {
                    for file in args
                        .iter()
                        .filter(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
                    {
                        self.judge_content_write(shell, unit.scope(), file, "writes to");
                    }
                }
            }
            "invoke-history" if shell == Shell::PowerShell => {
                self.add_finding(
                    Rule::Unknown,
                    "runs commands from the shell's history",
                    None,
                );
            }
            // `sudoedit FILE…` and `sudo -e FILE…` edit each file as root.
            "sudoedit" => {
                for file in unit
                    .args
                    .iter()
                    .filter(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
                {
                    self.judge_content_write(shell, unit.scope(), file, "edits");
                }
            }
            "sudo" => {
                if let Some(files) = crate::launch::sudo_edits(&unit.args) {
                    for file in files {
                        self.judge_content_write(shell, unit.scope(), file, "edits");
                    }
                }
            }
            "osascript" => self.add_finding(
                Rule::Unknown,
                "runs AppleScript the guard does not read",
                None,
            ),
            _ => {}
        }
    }

    /// Judges the commands of nircmd that change the machine themselves:
    ///
    /// - the registry (`regdelkey`, `regdelval`, `regsetval`)
    /// - a file it fills and deletes (`filldelete`)
    /// - `exitwin`, which shuts the computer down, restarts it or logs off
    ///
    /// Its commands that run a program are taken as launchers.
    fn judge_nircmd(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let Some(command) = args
            .first()
            .and_then(Arg::known)
            .map(str::to_ascii_lowercase)
        else {
            return;
        };
        match command.as_str() {
            "regdelkey" | "regdelval" | "regsetval" => {
                self.add_finding(Rule::SystemSettings, "changes the registry", args.get(1));
            }
            "filldelete" => {
                let files: Vec<&Arg> = args.iter().skip(1).collect();
                self.judge_delete(unit, &files, "deletes");
            }
            "exitwin" => self.add_finding(
                Rule::StopSystem,
                "shuts the computer down or restarts it",
                None,
            ),
            _ => {}
        }
    }
}

/// Returns the functions of rundll32 known to run nothing but themselves: locking the workstation.
///
/// Any other is native code the guard does not read.
fn rundll32_harmless(args: &[Arg]) -> bool {
    // PowerShell hands `user32.dll,LockWorkStation` on as two words.
    let joined = match args {
        [library, function, ..] if library.known().is_some_and(|text| !text.contains(',')) => {
            library
                .known()
                .zip(function.known())
                .map(|(library, function)| format!("{library},{function}"))
        }
        _ => args.first().and_then(Arg::known).map(str::to_string),
    };
    joined
        .map(|text| text.to_ascii_lowercase().replace(' ', ""))
        .is_some_and(|text| {
            let text = text.rsplit(['\\', '/']).next().unwrap_or(&text);
            matches!(
                text,
                "user32.dll,lockworkstation" | "user32,lockworkstation"
            )
        })
}

/// Returns whether `fc` is given `-l` before any operand.
///
/// `-l` lists the history and runs nothing. It counts in a bundle too
/// (`-ln`).
fn fc_lists(args: &[Arg]) -> bool {
    args.iter()
        .map_while(Arg::known)
        .take_while(|text| text.starts_with('-') && *text != "--")
        .any(|text| {
            text.strip_prefix('-').is_some_and(|bundle| {
                !bundle.starts_with(|c: char| c.is_ascii_digit()) && bundle.contains('l')
            })
        })
}
