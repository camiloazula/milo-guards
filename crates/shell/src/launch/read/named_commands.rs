//! Commands a program runs that the line names in a variable or an option.
//!
//! These run beside what the program does itself. Examples are
//! `GIT_SSH_COMMAND='…' git fetch`, `PAGER='…' git log`, `ssh -o
//! ProxyCommand='…' host`, `git rebase -x '…'`, `fd -x cmd` and `sort
//! --compress-program=prog`. Also, `cargo` may be told to run programs in
//! place of `rustc`, with the binaries it builds, and as its linker
//! (`--config build.rustc-wrapper=…`).
//!
//! Each is read as a command line of the shell the program hands it to. So
//! are `rsync -e` and `man -P`. Each is judged by every rule.

use super::git::{global as git_global, is_long as git_long};
use super::option_readers::{getopt_word, shell_word};
use crate::launch::Launch;
use std::collections::HashSet;

use crate::unit::{self, Arg, Unit};
use crate::Shell;

mod ssh;
mod tool_options;
mod variables;

pub(crate) use ssh::{ssh_config_file, ssh_written_files};
use ssh::{ssh_libraries, ssh_options, sshfs_options};
pub(crate) use tool_options::cargo_config_file;
pub(super) use tool_options::fd;
use tool_options::{
    cargo_options, git_options, less_options, rg_options, sort_options, with_cargo_arguments,
};
pub(in crate::launch) use variables::loaded_library;
use variables::{cargo_target_variable, CommandValueKind, Through, VARIABLES};
pub(crate) use variables::{command_variable, is_command_variable, loads_library};

/// Returns `launched` with `lines` run through `shell` besides.
pub(in crate::launch) fn besides(launched: Launch, shell: Shell, mut lines: Vec<Arg>) -> Launch {
    match launched {
        Launch::Itself => Launch::Commands {
            shell,
            commands: lines,
            moves: false,
        },
        Launch::Commands {
            shell: own,
            mut commands,
            moves,
        } if own == shell => {
            commands.append(&mut lines);
            Launch::Commands {
                shell,
                commands,
                moves,
            }
        }
        Launch::In(folder, folder_shell, inner) => Launch::In(
            folder,
            folder_shell,
            Box::new(besides(*inner, shell, lines)),
        ),
        other => Launch::Either(
            Box::new(other),
            Box::new(Launch::Commands {
                shell,
                commands: lines,
                moves: false,
            }),
        ),
    }
}

/// Returns the shell the program of `unit` runs what `through` says through.
fn shell_of(through: Through, unit: &Unit) -> Shell {
    match (through, unit.shell) {
        (Through::System, Shell::PowerShell | Shell::Cmd) => Shell::Cmd,
        _ => Shell::Posix,
    }
}

/// The commands a program runs that the line names, and their shell.
///
/// The shell is the one the program hands them to.
pub(in crate::launch) struct NamedCommands {
    pub(in crate::launch) shell: Shell,
    /// Each command, with whether a variable named it.
    pub(in crate::launch) commands: Vec<NamedCommand>,
    /// Whether the variables gave it more values than the guard reads.
    pub(in crate::launch) too_many: bool,
    /// The libraries its options tell it to load (`ssh -I lib.so`).
    pub(in crate::launch) libraries: Vec<Arg>,
}

/// One command a program runs that the line names.
pub(in crate::launch) struct NamedCommand {
    /// The command line.
    pub(in crate::launch) line: Arg,
    /// Whether a variable named it, rather than one of the program's options.
    pub(in crate::launch) from_variable: bool,
}

/// The most values the line may give the variables one program reads.
///
/// Each is a command it may run, and a line that sets them again and again
/// would have every value read at every program. Past it, the line is
/// unreadable.
const MOST_VALUES: usize = 64;

/// The most values of the command-naming variables walked for one program.
///
/// The variables are those that name a command any program runs. Past this, the
/// line is unreadable, as it is past [`MOST_VALUES`].
const MOST_WALKED: usize = 4 * MOST_VALUES;

/// The least budget, in bytes, that reading a variable's command costs.
///
/// Even a short one is a parse of its own. So a line that runs it at every
/// program of thousands is stopped after about a thousand.
pub(in crate::launch) const LEAST_READ: usize = 64;

/// Why a line is unreadable when variables set too many commands.
///
/// They set too many when past [`MOST_VALUES`], or past the bound on what the
/// commands variables set are read for.
pub(in crate::launch) const TOO_MANY: &str =
    "runs the command a variable sets too many times to read";

/// The program name [`VARIABLES`] keys the editor of Ruby's tools by.
///
/// That editor is what `bundle open` and `rails credentials:edit` run (see
/// [`opens_in_editor`]).
const RUBY_EDITOR: &str = "ruby-editor";

/// The same for `gem open`, which also reads `GEM_EDITOR` and takes `-e`.
const GEM_EDITOR: &str = "gem-editor";

/// Whether the program `key` with `args` opens a file in the user's editor:
///
/// - `bundle open GEM` (`BUNDLER_EDITOR`, `VISUAL`, `EDITOR`)
/// - `gem open GEM` (`-e`, `GEM_EDITOR`, `VISUAL`, `EDITOR`)
/// - rails' `credentials:edit` and `encrypted:edit`
fn opens_in_editor(key: &str, args: &[Arg]) -> bool {
    if matches!(key, "bundle" | "bundler") {
        return super::wrappers::bundle_opens(key, args);
    }
    if super::interpreters::is_gem(key) {
        return super::wrappers::gem_opens(args);
    }
    super::interpreters::rails_or_rake(key, args).is_some_and(|read| {
        read.is_ok_and(|(task, rest)| {
            task == super::interpreters::RubyTask::Rails
                && rest.first().is_some_and(|word| {
                    word.known().is_none_or(|text| {
                        matches!(text, "credentials:edit" | "encrypted:edit" | "secrets:edit")
                    })
                })
        })
    })
}

/// Returns the commands the program `key` of `unit` runs that the line names.
///
/// Each comes with whether a variable named it. The answer also gives the shell
/// the program hands them to.
pub(in crate::launch) fn commands(key: &str, unit: &Unit) -> NamedCommands {
    let key = editing_key(key, unit);
    let mut found = Vec::new();
    let mut through = Through::System;
    let mut libraries = Vec::new();
    let mut seen = HashSet::new();
    let mut too_many = false;
    for (programs, variables, how) in VARIABLES {
        if !programs.contains(&key) {
            continue;
        }
        through = *how;
        // The values of the variables the program reads, the last given
        // first, up to the most read. The walk follows the values of the
        // variables that name a command only, and stops past a bound on
        // those. So its cost is not the length of the line.
        let given = given_values(key, unit, variables, &mut too_many);
        for (kind, value) in given.into_iter().rev() {
            // An empty value, or PowerShell's `$null`, which removes the
            // variable, names no command: the program runs its own. A value
            // the line gives again is read once.
            if matches!(value, Arg::Null)
                || value.known().is_some_and(|text| text.trim().is_empty())
                || !seen.insert((kind, value.known().is_some(), value.text()))
            {
                continue;
            }
            let line = read_value(value, kind);
            found.push(NamedCommand {
                line: if key == "cargo" {
                    with_cargo_arguments(line)
                } else {
                    line
                },
                from_variable: true,
            });
        }
    }
    let options = option_commands(key, unit, &mut through, &mut libraries);
    found.extend(options.into_iter().map(|line| NamedCommand {
        line,
        from_variable: false,
    }));
    NamedCommands {
        shell: shell_of(through, unit),
        commands: found,
        too_many,
        libraries,
    }
}

/// Returns the commands the options of the program `key` of `unit` name.
///
/// A program that hands them to a shell of its own says so in `through`. The
/// libraries its options load go in `libraries`.
fn option_commands(
    key: &str,
    unit: &Unit,
    through: &mut Through,
    libraries: &mut Vec<Arg>,
) -> Vec<Arg> {
    match key {
        "git" => {
            *through = Through::Posix;
            git_options(&unit.args)
        }
        "ssh" | "slogin" | "scp" | "sftp" | "autossh" | "ssh-copy-id" => {
            libraries.extend(ssh_libraries(key, &unit.args));
            ssh_options(key, &unit.args)
        }
        "sshfs" => sshfs_options(&unit.args),
        "mosh" => values_of(&unit.args, None, |text| text == "--ssh", "", &[]),
        "sort" if unit.shell == Shell::Posix => sort_options(&unit.args),
        "less" if unit.shell != Shell::Cmd => {
            *through = Through::Posix;
            less_options(&unit.args)
        }
        "rg" => rg_options(&unit.args),
        "cargo" => cargo_options(&unit.args),
        // `gem open -e COMMAND` (`--editor`) opens the gem in COMMAND.
        GEM_EDITOR => values_of(&unit.args, Some('e'), |text| text == "--editor", "", &[]),
        _ => Vec::new(),
    }
}

/// Returns the program name `key` stands for as [`VARIABLES`] keys it.
///
/// So `sudo -e` runs the editor `sudoedit` runs. A Ruby tool that opens an
/// editor runs the editor of Ruby's tools.
fn editing_key<'a>(key: &'a str, unit: &Unit) -> &'a str {
    if key == "sudo" && super::sudo::sudo_edits(&unit.args).is_some() {
        "sudoedit"
    } else if opens_in_editor(key, &unit.args) {
        if super::interpreters::is_gem(key) {
            GEM_EDITOR
        } else {
            RUBY_EDITOR
        }
    } else {
        key
    }
}

/// Returns the values the line gives the `variables` that the program `key` reads.
///
/// They come newest first, each with how it is read. `too_many` is set past the
/// bounds.
fn given_values<'u>(
    key: &str,
    unit: &'u Unit,
    variables: &[(&str, CommandValueKind)],
    too_many: &mut bool,
) -> Vec<(CommandValueKind, &'u Arg)> {
    let mut given = Vec::new();
    for (walked, (name, value)) in unit.argument_variables.commands_newest_first().enumerate() {
        if walked == MOST_WALKED {
            *too_many = true;
            break;
        }
        let kind = variables
            .iter()
            .find(|(variable, _)| variable == name)
            .map(|&(_, kind)| kind)
            .or_else(|| {
                (key == "cargo")
                    .then(|| cargo_target_variable(name))
                    .flatten()
            });
        if let Some(kind) = kind {
            if given.len() == MOST_VALUES {
                *too_many = true;
                break;
            }
            given.push((kind, value));
        }
    }
    given
}

/// Returns the command line a value of `kind` is:
///
/// - A line is as it is.
/// - A program is a line of that one word.
/// - A preprocessor's line comes after the marks that tell how less reads it.
///
/// A dynamic value stays one.
fn read_value(value: &Arg, kind: CommandValueKind) -> Arg {
    let Some(text) = value.known() else {
        return value.clone();
    };
    match kind {
        CommandValueKind::Line => Arg::Known(text.to_string()),
        CommandValueKind::Program => Arg::Known(shell_word(text)),
        CommandValueKind::Preprocessor => {
            Arg::Known(text.trim_start().trim_start_matches(['|', '-']).to_string())
        }
    }
}

/// Returns the values of an option, before a `--`, as a `getopt`-style program gives them.
///
/// - For `letter`: `-x VALUE` and `-xVALUE`, also at the end of a bundle
///   (`-ix VALUE`).
/// - For a long name `long` says is the one: `--name VALUE` and
///   `--name=VALUE`. git takes a prefix of it.
///
/// `short` are the other letters that take a value, whose value is skipped.
/// A long option of `long_values` takes the next word unless its value
/// follows `=`.
fn values_of(
    args: &[Arg],
    letter: Option<char>,
    long: impl Fn(&str) -> bool,
    short: &str,
    long_values: &[&str],
) -> Vec<Arg> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let Some(text) = arg.known() else {
            // `--name=$VALUE` and `-x$VALUE`: the value is dynamic.
            found.extend(unit::unknown_joined(arg, &long));
            found.extend(unit::unknown_attached(arg, |c| Some(c) == letter, short));
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(name) = text.strip_prefix("--") {
            let (name, joined) = name
                .split_once('=')
                .map_or((name, None), |(name, value)| (name, Some(value)));
            if !name.is_empty() && long(&format!("--{name}")) {
                if let Some(value) = joined {
                    found.push(Arg::Known(value.to_string()));
                } else {
                    found.extend(args.get(at).cloned());
                    at += 1;
                }
            } else if joined.is_none() && long_values.contains(&name) {
                at += 1;
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            continue;
        };
        for (index, found_letter) in bundle.char_indices() {
            let rest = &bundle[index + found_letter.len_utf8()..];
            if Some(found_letter) == letter {
                if rest.is_empty() {
                    found.extend(args.get(at).cloned());
                    at += 1;
                } else {
                    found.push(Arg::Known(rest.to_string()));
                }
                break;
            }
            if short.contains(found_letter) {
                at += usize::from(rest.is_empty());
                break;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::ssh::ssh_setting;
    use super::*;

    fn words(text: &[&str]) -> Vec<Arg> {
        text.iter()
            .map(|word| Arg::Known((*word).to_string()))
            .collect()
    }

    #[test]
    fn an_ssh_setting_names_a_command_by_its_key_in_any_case() {
        assert_eq!(ssh_setting("ProxyCommand=nc %h %p"), Some("nc %h %p"));
        assert_eq!(ssh_setting("proxycommand nc %h %p"), Some("nc %h %p"));
        assert_eq!(ssh_setting("LocalCommand = x"), Some("x"));
        assert_eq!(ssh_setting("KnownHostsCommand=x"), Some("x"));
        assert_eq!(ssh_setting("ProxyCommand=none"), None);
        assert_eq!(ssh_setting("ProxyCommand="), None);
        assert_eq!(ssh_setting("ProxyJump=jump"), None);
    }

    #[test]
    fn values_are_read_where_getopt_reads_them() {
        let found = values_of(
            &words(&["-ix", "a", "-xb", "--", "-x", "c"]),
            Some('x'),
            |_| false,
            "",
            &[],
        );
        assert_eq!(found, words(&["a", "b"]));
        let found = values_of(
            &words(&["-o", "-x", "-x", "a"]),
            Some('x'),
            |_| false,
            "o",
            &[],
        );
        assert_eq!(found, words(&["a"]));
        let found = values_of(
            &words(&["--ex=a", "--exec", "b", "--onto", "--exec"]),
            None,
            |text| git_long(text, "exec"),
            "",
            &["onto"],
        );
        assert_eq!(found, words(&["a", "b"]));
    }

    #[test]
    fn a_preprocessor_is_read_after_its_marks() {
        let line = |text: &str| {
            read_value(
                &Arg::Known(text.to_string()),
                CommandValueKind::Preprocessor,
            )
        };
        assert_eq!(line("|lesspipe %s"), Arg::Known("lesspipe %s".to_string()));
        assert_eq!(line("||-x %s"), Arg::Known("x %s".to_string()));
        assert_eq!(line("lesspipe %s"), Arg::Known("lesspipe %s".to_string()));
    }

    #[test]
    fn a_variable_is_named_in_any_case_on_windows() {
        assert_eq!(command_variable("git_ssh_command"), Some("GIT_SSH_COMMAND"));
        assert!(is_command_variable("PAGER"));
        assert!(!is_command_variable("pager"));
        assert_eq!(command_variable("PATH"), None);
    }
}
