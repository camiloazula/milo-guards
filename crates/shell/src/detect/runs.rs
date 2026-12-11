//! The rules about what a line runs: a file it writes and then runs, a program
//! it runs from outside the workspace, and the script a shell or interpreter runs.

use std::borrow::Cow;
use std::collections::HashMap;

use super::downloads::separators;
use super::loads::{preloaded, ruby_path, LOADS_OUTSIDE, SCRIPT_OUTSIDE, UNSEEN_SCRIPT};
use super::{interactive, settings, starts_no_shell, Checker, STARTS_NOTHING, WINDOWS_EXTENSIONS};
use crate::launch::{
    after_run, cluster, fish_codes, is_interpreter, is_ruby, is_shell, is_stdin,
    loads_ruby_libraries, long_option, options, own_args, powershell_file, shell_family,
    single_dash, uv_script, Dashed, FishCodes, BUN_VALUES, DENO_VALUES,
};
use crate::path::{Access, Place};
use crate::powershell::Params;
use crate::said::Said;
use crate::unit::{Arg, Dir, Reads, Scope, Unit};
use crate::{path, startup, Rule, Shell};

/// The script a shell or interpreter runs from a file: its first operand
/// after its options and their values; `None` for a module (`python -m`).
fn script_operands<'a>(key: &str, args: &'a [Arg], shell: Shell) -> Vec<Cow<'a, Arg>> {
    if is_shell(key) {
        return shell_scripts(key, args);
    }
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args);
    }
    script_operand(key, args, shell).into_iter().collect()
}

/// The script an interpreter runs, or a shell's, by the reading that takes no
/// word for a letter it does not know (see [`shell_scripts`]).
pub(super) fn script_operand<'a>(key: &str, args: &'a [Arg], shell: Shell) -> Option<Cow<'a, Arg>> {
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args).into_iter().next();
    }
    // `uv run file.py` runs Python on the file.
    if key == "uv" {
        return uv_script(args, shell).map(Cow::Borrowed);
    }
    if is_shell(key) {
        return shell_scripts(key, args).into_iter().next();
    }
    // `bun run file` and `deno run file` run the file after the subcommand,
    // which may stand after options (`bun --hot run file`).
    let values: &[&str] = match key {
        "bun" => &BUN_VALUES,
        "deno" => &DENO_VALUES,
        // An interpreter's script is read with its own table of options.
        _ => {
            let args = own_args(key, args);
            return options(key, args).script.map(|at| Cow::Borrowed(&args[at]));
        }
    };
    let args = after_run(key, args);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-m") => return None,
            Some("--") => return iter.next().map(Cow::Borrowed),
            Some(text) if values.contains(&text) => {
                iter.next();
            }
            Some(text) if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) => {}
            _ => return Some(Cow::Borrowed(arg)),
        }
    }
    None
}

/// The script a POSIX shell runs from a file, or the program a `-c` string
/// runs when that is a path (`bash -c /opt/x.sh`): its first operand after
/// its options. A shell given `-c` runs the string, and one given `-s` reads
/// what to run from its input: neither runs a file. The words a cluster of
/// flags takes are the shell's (see [`cluster`]). fish runs each command it
/// is given.
fn shell_scripts<'a>(key: &str, args: &'a [Arg]) -> Vec<Cow<'a, Arg>> {
    if shell_family(key) == Some("fish") {
        let FishCodes {
            codes, commands, ..
        } = fish_codes(args);
        if !codes.is_empty() {
            let mut scripts: Vec<Cow<'a, Arg>> = codes
                .iter()
                .filter_map(|(code, _)| code.known().and_then(command_program))
                .map(|program| Cow::Owned(Arg::Known(program)))
                .collect();
            // With no `-c`, fish runs what it is handed besides.
            if commands == 0 {
                scripts.extend(shell_script(key, args));
            }
            return scripts;
        }
    }
    shell_script(key, args).into_iter().collect()
}

fn shell_script<'a>(key: &str, args: &'a [Arg]) -> Option<Cow<'a, Arg>> {
    let (mut command, mut input) = (false, false);
    // Whether every word so far is a long option (see `dashed_options`).
    let mut leading = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let spelled;
        let dashed = match arg.known() {
            Some(text) if leading => single_dash(key, text),
            _ => Dashed::No,
        };
        let text = match (arg.known(), dashed) {
            (_, Dashed::Long(long)) => {
                spelled = long;
                Some(spelled.as_str())
            }
            // The word may be a flag or an option: no script is named.
            (_, Dashed::Either) => return None,
            (text, Dashed::No) => text,
        };
        leading &= text.is_some_and(|text| text.starts_with("--"));
        let operand = match text {
            Some("--") => iter.next(),
            Some(text) if text.starts_with("--") => {
                if long_option(key, text).skip {
                    iter.next();
                }
                continue;
            }
            Some(text) if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) => {
                let flags = cluster(key, text);
                command |= text[1..].contains('c');
                input |= text[1..].contains('s');
                for _ in 0..flags.taken {
                    iter.next();
                }
                continue;
            }
            _ => Some(arg),
        };
        let operand = operand?;
        return if input {
            None
        } else if command {
            // The string runs as a command line: a program it starts by a
            // path is a script outside the workspace as one it is given is.
            operand
                .known()
                .and_then(command_program)
                .map(|program| Cow::Owned(Arg::Known(program)))
        } else {
            Some(Cow::Borrowed(operand))
        };
    }
    None
}

/// Whether the program `path`, a unit runs by its path, is a script: in
/// PowerShell one of `.ps1`, `.psm1`, `.bat` and `.cmd`, and by `&` or `.` a
/// path with no extension too; in cmd a `.bat` or `.cmd`. A program (`.exe`,
/// `.com`) is not, nor is a file of another kind.
fn runs_as_script(unit: &Unit, path: &str) -> bool {
    let extensions: &[&str] = match unit.shell {
        Shell::Posix => return false,
        Shell::PowerShell => &["ps1", "psm1", "bat", "cmd"],
        Shell::Cmd => &["bat", "cmd"],
    };
    match path::extension(path, unit.shell) {
        Some(extension) => extensions
            .iter()
            .any(|script| extension.eq_ignore_ascii_case(script)),
        None => unit.called,
    }
}

/// The program the command line `text` starts, with its quotes off, when it
/// is a path: the first word after any assignments of variables and the
/// words that start another command (`exec`, `command`, `nohup`).
fn command_program(text: &str) -> Option<String> {
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let first = rest.chars().next()?;
        let (word, after) = if matches!(first, '"' | '\'') {
            let inner = &rest[1..];
            let end = inner.find(first)?;
            (inner[..end].to_string(), &inner[end + 1..])
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..end].to_string(), &rest[end..])
        };
        let assignment = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        if assignment
            || matches!(
                word.as_str(),
                "exec" | "command" | "builtin" | "nohup" | "time"
            )
        {
            rest = after;
            continue;
        }
        return word.contains('/').then_some(word);
    }
}

/// Whether code in a temporary folder is the line's own, which a script
/// run from outside the workspace is not.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TempFolders {
    /// A path in a temporary folder is not flagged.
    Allowed,
    /// A path in a temporary folder is flagged like any other outside path.
    Refused,
}

/// What the path a script is run or loaded from names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PathKind {
    /// A file.
    File,
    /// A folder given as an argument is one of the workspace, not one that
    /// holds it (`..`).
    Folder,
}

impl Checker<'_> {
    /// A shell or interpreter that runs a script the same line writes, so
    /// what it does is not in the line. PowerShell runs a file by `-File`
    /// (`pwsh`, a first word that is not a parameter, too) and
    /// `Invoke-Command -FilePath` (`Start-Job` and `Start-ThreadJob` take it
    /// the same), and a name with no extension may be the
    /// `.ps1` it tries first.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn write_then_run(&mut self, at: usize, unit: &Unit, key: &str) {
        // The folder ruby's `-C`, `-X` and `-x` move to, when only known when
        // it runs.
        if is_ruby(key) {
            let dirs = options(key, own_args(key, &unit.args)).dirs;
            // Each moves from where the one before it landed.
            let mut landed: Option<Arg> = None;
            for (at, dir) in dirs.iter().enumerate() {
                if at >= crate::launch::MOST_MOVES {
                    self.add(Rule::Unknown, LOADS_OUTSIDE, Some(dir));
                    break;
                }
                let dir = match &landed {
                    Some(_) => path::within(landed.as_ref(), dir, unit.shell),
                    None => dir.clone(),
                };
                if dir.known().is_none() {
                    self.add(Rule::Unknown, LOADS_OUTSIDE, Some(&dir));
                } else {
                    self.runs_outside(
                        unit,
                        &dir,
                        TempFolders::Allowed,
                        LOADS_OUTSIDE,
                        PathKind::Folder,
                    );
                }
                landed = Some(dir);
            }
        }
        // The configuration file `gem` reads first is read as `GEMRC` is.
        if crate::launch::is_gem(key) {
            for file in crate::launch::gem_config_files(&unit.args) {
                self.runs_outside(
                    unit,
                    &file,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::Folder,
                );
            }
        }
        // The files, folders and libraries rake's options name.
        if let Some(args) = crate::launch::rake_arguments(key, &unit.args) {
            let read = crate::launch::rake_options(args);
            for path in read.paths {
                self.runs_outside(
                    unit,
                    &path,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::Folder,
                );
            }
            // `-g` (`--system`) loads the rakefiles of `~/.rake`.
            if read.system {
                self.add(Rule::Unknown, LOADS_OUTSIDE, None);
            }
            // `NAME=VALUE` is set in rake's own environment: a variable
            // Ruby loads code through is read as the line's own is, and
            // `TEST` and `SPEC` name the files the test tasks run.
            let windows = unit.shell != Shell::Posix || self.resolver.windows_machine();
            for (name, value) in &read.variables {
                self.ruby_loader_value(unit, key, name, value, windows);
            }
            // `-R` takes a list of folders.
            let separator = if unit.shell == Shell::Posix && !self.resolver.windows_machine() {
                ':'
            } else {
                ';'
            };
            for list in read.lists {
                let parts = match list.known() {
                    Some(text) => text
                        .split(separator)
                        .filter(|part| !part.is_empty())
                        .map(|part| Arg::Known(part.to_string()))
                        .collect(),
                    None => vec![list],
                };
                for part in parts {
                    self.runs_outside(
                        unit,
                        &part,
                        TempFolders::Refused,
                        LOADS_OUTSIDE,
                        PathKind::Folder,
                    );
                }
            }
        }
        // `rvm in DIR do CMD` reads the `.rvmrc` of DIR, which is a script.
        if key == "rvm" {
            if let Some(dir) = crate::launch::rvm_in(&unit.args) {
                self.runs_outside(
                    unit,
                    &dir,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::Folder,
                );
            }
        }
        // A gem given by its file is unpacked and its extensions built, and
        // a Ruby's definition file is a script.
        if crate::launch::is_gem(key) {
            for file in crate::launch::gem_local_files(&unit.args) {
                self.runs_outside(
                    unit,
                    &file,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::File,
                );
            }
        }
        if let Some(definition) = crate::launch::rbenv_definition(key, &unit.args) {
            self.runs_outside(
                unit,
                &definition,
                TempFolders::Refused,
                SCRIPT_OUTSIDE,
                PathKind::File,
            );
        }
        // The file `rails new --rc` reads its options from.
        if let Some(file) = crate::launch::rails_rc(key, &unit.args) {
            self.runs_outside(
                unit,
                &file,
                TempFolders::Refused,
                LOADS_OUTSIDE,
                PathKind::File,
            );
        }
        // The libraries, load paths and files of rspec's and rubocop's
        // options, and the spec files rspec runs, are code the guard does not
        // read where they are not the workspace's own.
        if let Some(read) = crate::launch::tool_loads(key, &unit.args) {
            let separator = if unit.shell == Shell::Posix && !self.resolver.windows_machine() {
                ':'
            } else {
                ';'
            };
            for library in read.libraries {
                // A library by name is one of the installed ones.
                if library.known().is_none_or(ruby_path) {
                    self.runs_outside(
                        unit,
                        &library,
                        TempFolders::Refused,
                        LOADS_OUTSIDE,
                        PathKind::Folder,
                    );
                }
            }
            for list in read.paths {
                let parts = match list.known() {
                    Some(text) => text
                        .split(separator)
                        .filter(|part| !part.is_empty())
                        .map(|part| Arg::Known(part.to_string()))
                        .collect(),
                    None => vec![list],
                };
                for part in parts {
                    self.runs_outside(
                        unit,
                        &part,
                        TempFolders::Refused,
                        LOADS_OUTSIDE,
                        PathKind::Folder,
                    );
                }
            }
            for place in read.places {
                self.runs_outside(
                    unit,
                    &place,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::Folder,
                );
            }
            // A folder that holds the workspace (`..`) is one of its own
            // projects' as far as the tool goes: it reads the configuration
            // and the specs of the folders it walks.
            for file in read.files {
                self.runs_outside(
                    unit,
                    &file,
                    TempFolders::Allowed,
                    SCRIPT_OUTSIDE,
                    PathKind::Folder,
                );
            }
        }
        let (files, why): (Vec<Arg>, &str) = match key {
            "powershell" | "pwsh" => (
                powershell_file(&unit.args).into_iter().collect(),
                SCRIPT_OUTSIDE,
            ),
            "invoke-command" | "start-job" | "start-threadjob"
                if unit.shell == Shell::PowerShell =>
            {
                let params = Params::read(&unit.args);
                let file = params
                    .values(&["filepath"])
                    .first()
                    .map(|file| (*file).clone());
                (file.into_iter().collect(), SCRIPT_OUTSIDE)
            }
            // A string that is one word is a path to a file it runs.
            "invoke-expression" if unit.shell == Shell::PowerShell => {
                let word = crate::launch::expression_script(&unit.args).filter(|script| {
                    script
                        .known()
                        .is_some_and(|text| !text.contains(char::is_whitespace))
                });
                (word.into_iter().cloned().collect(), SCRIPT_OUTSIDE)
            }
            // A module by its path loads the code in it.
            "import-module" if unit.shell == Shell::PowerShell => {
                let params = Params::read(&unit.args);
                let modules = params
                    .values(&["name"])
                    .into_iter()
                    .chain(params.positional.iter().copied())
                    .flat_map(|module| unit.list(module).unwrap_or_else(|| vec![module]))
                    .cloned()
                    .collect();
                (modules, "loads a module from outside the workspace")
            }
            _ => (Vec::new(), SCRIPT_OUTSIDE),
        };
        if !files.is_empty() {
            for file in &files {
                let before = self.found.len();
                self.runs_written(unit, file, unit.dir.as_deref());
                if self.found.len() == before {
                    self.extension_then_run(unit, file);
                }
                if self.found.len() == before {
                    self.runs_outside(unit, file, TempFolders::Allowed, why, PathKind::File);
                }
            }
            return;
        }
        let runner = is_shell(key)
            || is_interpreter(key)
            || key == "uv"
            || (unit.shell == Shell::Posix && matches!(key, "source" | "."));
        if !runner {
            return;
        }
        // `node -r ./s.js main.js`: a module loaded before the script runs as
        // the script does.
        let semicolon = unit.shell != Shell::Posix || self.resolver.windows_machine();
        // After a `-C`, what is relative is from the folder it moved to.
        let moved = crate::launch::ruby_moved(key, unit);
        for module in preloaded(key, &unit.args, unit.shell, semicolon) {
            self.runs_written(unit, &module, unit.dir.as_deref());
            // `ruby -r /tmp/x` and `-I /tmp -r x` load the file there, which
            // is not the workspace's own code: `-r/tmp/x` too.
            if loads_ruby_libraries(key) {
                let module = match moved {
                    Some(_) => path::within(moved.as_ref(), &module, unit.shell),
                    None => module,
                };
                self.runs_outside(
                    unit,
                    &module,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::Folder,
                );
            }
        }
        for script in script_operands(key, &unit.args, unit.shell) {
            let from_moved;
            let script: &Arg = match moved {
                Some(_) => {
                    from_moved = path::within(moved.as_ref(), &script, unit.shell);
                    &from_moved
                }
                None => &script,
            };
            // `bash /dev/fd/3 3< x` runs the file the line opens on the
            // descriptor.
            if let Some(number) = script
                .known()
                .and_then(|text| path::descriptor(text, unit.shell))
                .filter(|number| *number != 0)
            {
                let reads = if is_shell(key) || matches!(key, "source" | ".") {
                    Reads::Shell
                } else {
                    Reads::Interpreter
                };
                self.runs_descriptor(at, unit, script, number, reads);
                continue;
            }
            let before = self.found.len();
            self.runs_written(unit, script, unit.dir.as_deref());
            // `source` and `.` run the file in the shell itself, so a file
            // outside the workspace is judged as `bash FILE` judges it.
            if self.found.len() == before {
                self.runs_outside(
                    unit,
                    script,
                    TempFolders::Allowed,
                    SCRIPT_OUTSIDE,
                    PathKind::File,
                );
            }
        }
    }

    /// `unit`, the one at `at`, runs `script`, the descriptor `number`
    /// (`bash /dev/fd/3`): the file the redirect the shell uses opens on it
    /// (`3< install.sh`; of those that cover the unit, the one on the
    /// narrowest command or group, and of those the last), judged as `bash
    /// install.sh` is, and its input when that is what the redirect opens. A descriptor the command does
    /// not open a file on, one a here-document or a here-string fills, and
    /// one opened on another descriptor, were opened where the line does not
    /// show, so what they hold is only known when it runs; so is a file that
    /// is, and a download when it is a process substitution that downloads.
    fn runs_descriptor(&mut self, at: usize, unit: &Unit, script: &Arg, number: u64, reads: Reads) {
        let split = self.split;
        let index = self.descriptors.get_or_insert_with(|| {
            let mut last: HashMap<u64, HashMap<(usize, usize, usize), usize>> = HashMap::new();
            for (at, opening) in split.openings.iter().enumerate() {
                last.entry(opening.number)
                    .or_default()
                    .insert((opening.units.start, opening.units.end, opening.width), at);
            }
            last.into_iter()
                .map(|(number, ranges)| {
                    let mut all: Vec<usize> = ranges.into_values().collect();
                    all.sort_unstable();
                    (number, all)
                })
                .collect()
        });
        // The one the shell uses: of those that cover the unit, the one on
        // the narrowest command or group (the shell opens a group's first,
        // and the command's own over it), and of those on the same, the
        // last.
        let opened = index.get(&number).and_then(|all| {
            all.iter()
                .rev()
                .map(|at| &split.openings[*at])
                .filter(|opening| opening.units.contains(&at))
                .min_by_key(|opening| opening.width)
        });
        // A file it opens for input; text, a copy or a close of another
        // descriptor, or a file opened for output, is not a script that is
        // on the line. Nor is any, when an `exec` with no command opened or
        // closed the descriptor in the shell itself: that is what the
        // commands after it get, whatever a group opened.
        let redirect = opened
            .and_then(|opening| opening.redirect)
            .map(|at| &split.redirects[at])
            .filter(|redirect| redirect.input && !split.reopened.contains(&number));
        let Some(redirect) = redirect else {
            self.add(Rule::Unknown, UNSEEN_SCRIPT, Some(script));
            return;
        };
        let file = &redirect.target;
        let Some(text) = file.known() else {
            if split.downloads.contains(file.text()) {
                self.add(Rule::RunDownloaded, Said::downloaded_script(), None);
            } else {
                self.add(Rule::Unknown, UNSEEN_SCRIPT, Some(file));
            }
            return;
        };
        if is_stdin(text) {
            self.reads(unit, reads);
        } else if path::descriptor(text, unit.shell).is_some() {
            self.add(Rule::Unknown, UNSEEN_SCRIPT, Some(file));
        } else {
            // The file is opened from where the shell opens the redirect: a
            // group's, before its commands move the line.
            let from: Vec<Option<&Arg>> = match opened {
                Some(opening) if !opening.from.is_empty() => {
                    opening.from.iter().map(Option::as_deref).collect()
                }
                _ => vec![unit.dir.as_deref()],
            };
            let before = self.found.len();
            for dir in from {
                self.runs_written(unit, file, dir);
                if self.found.len() == before {
                    let scope = Scope {
                        dir,
                        hidden: unit.hidden,
                    };
                    self.runs_outside_from(
                        unit,
                        scope,
                        file,
                        TempFolders::Allowed,
                        SCRIPT_OUTSIDE,
                        PathKind::File,
                    );
                }
                if self.found.len() != before {
                    break;
                }
            }
        }
    }

    /// A script a shell or an interpreter runs by its path from outside
    /// every workspace folder and temporary folder (`bash ~/.ssh/x`,
    /// `python3 /opt/x.py`): it is not the workspace's own code, which a
    /// script file in the workspace is, and the guard does not read it. A
    /// path only known when it runs is said so elsewhere. A library a Ruby
    /// is told to load first (`ruby -r /tmp/x`) is code the line does not
    /// show wherever it is, a temporary folder too (`temp` is `Refused`).
    pub(super) fn runs_outside(
        &mut self,
        unit: &Unit,
        script: &Arg,
        temp: TempFolders,
        why: &'static str,
        kind: PathKind,
    ) {
        self.runs_outside_from(unit, unit.scope(), script, temp, why, kind);
    }

    /// [`Self::runs_outside`], for a path read from the folder `scope` says
    /// and not the one `unit` runs in (a file a redirect opens, which the
    /// shell does before the command it is on moves the line).
    fn runs_outside_from(
        &mut self,
        unit: &Unit,
        scope: Scope<'_>,
        script: &Arg,
        temp: TempFolders,
        why: &'static str,
        kind: PathKind,
    ) {
        let temp_ok = temp == TempFolders::Allowed;
        // An init script is judged as the program it is.
        if script.known().is_some_and(settings::is_init_script) {
            return;
        }
        let place = self.place(unit.shell, scope, script, Access::Item);
        // A folder given as an argument is one of the workspace, not one that
        // holds it (`..`).
        let ours = matches!(
            place,
            Place::Inside
                | Place::Workspace { exact: true }
                | Place::Null
                | Place::Sensitive(_, milo_guards_core::Sensitivity::History)
        ) || (kind == PathKind::File && matches!(place, Place::Workspace { .. }))
            || (temp_ok && matches!(place, Place::Temp { .. } | Place::Unknown));
        // A script read from the line's input is what the rules of the
        // input judge (`runs commands read from its input`, a download piped
        // in); a library Ruby is told to load from it is not read by them.
        let input = temp_ok
            && matches!(
                script.known(),
                Some("/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
            );
        if !ours && !input {
            self.add(Rule::Unknown, why, Some(script));
        }
    }

    /// A program started by a path (`./x.sh`, `x/run`, `/tmp/x`) is that
    /// file run as the program, as `sh x.sh` runs it, so it is checked
    /// against the files the line writes the same way. A bare name is looked
    /// up in `PATH`, not in the folder, so it is not a file the line wrote;
    /// cmd looks in the working folder first, so a bare name there is the
    /// file when the line writes one of that name (not judged when it cannot
    /// be placed: `dir` and `echo` are programs of cmd, not files). For a
    /// Windows shell a name with no extension may be the file with one of
    /// the executable extensions (`a` runs `a.bat`), and PowerShell also
    /// tries `a.ps1` first. A script it runs by its path, from outside the
    /// workspace, is unknown as one `powershell -File` is given is, and
    /// the same when it is run by PowerShell's `&` or `.`: a path to a
    /// `.ps1`, `.psm1`, `.bat` or `.cmd`, however it is run, and a path with
    /// no extension run by `&` or `.`; in cmd a path to a `.bat` or `.cmd`.
    /// A program (`.exe`) outside the workspace is not judged, as `/opt/x`
    /// is not in a POSIX shell.
    pub(super) fn program_then_run(&mut self, unit: &Unit) {
        let Some(program) = unit.program.known() else {
            return;
        };
        let by_path = program.contains(separators(unit.shell));
        if !by_path && unit.shell != Shell::Cmd {
            return;
        }
        let before = self.found.len();
        if by_path {
            self.runs_written(unit, &unit.program, unit.dir.as_deref());
            if self.found.len() != before {
                return;
            }
        } else if self.names_written(unit, program) {
            self.add_run_written(&unit.program);
            return;
        }
        self.extension_then_run(unit, &unit.program);
        // A script run by its path from outside the workspace is judged as
        // `powershell -File` judges it.
        if by_path && self.found.len() == before && runs_as_script(unit, program) {
            self.runs_outside(
                unit,
                &unit.program,
                TempFolders::Allowed,
                SCRIPT_OUTSIDE,
                PathKind::File,
            );
        }
    }

    /// `script`, a name with no extension, run on a Windows shell: it may be
    /// the file the line writes with one of the executable extensions, and
    /// PowerShell tries `.ps1` first.
    fn extension_then_run(&mut self, unit: &Unit, script: &Arg) {
        let Some(name) = script.known() else {
            return;
        };
        let last = name.rsplit(separators(unit.shell)).next().unwrap_or(name);
        if unit.shell == Shell::Posix || last.contains('.') {
            return;
        }
        let first = (unit.shell == Shell::PowerShell).then_some(".ps1");
        if first
            .into_iter()
            .chain(WINDOWS_EXTENSIONS)
            .any(|extension| self.names_written(unit, &format!("{name}{extension}")))
        {
            self.add_run_written(script);
        }
    }

    /// Whether the line writes the file `name` names from where `unit` runs,
    /// or from any other folder the line may be in then (see
    /// [`Unit::elsewhere`] and [`Unit::stayed`]).
    fn names_written(&self, unit: &Unit, name: &str) -> bool {
        std::iter::once(unit.dir.as_deref())
            .chain(unit.elsewhere.iter().map(Option::as_deref))
            .chain(unit.stayed.iter().map(Option::as_deref))
            .any(|dir| {
                self.pattern_written(dir, name, unit.shell)
                    || self
                        .resolver
                        .file_key(dir, &Arg::Known(name.to_string()), unit.shell)
                        .is_some_and(|wanted| self.written.contains(&wanted))
            })
    }

    fn add_run_written(&mut self, script: &Arg) {
        self.add(
            Rule::Unknown,
            "runs a script the same line writes",
            Some(script),
        );
    }

    /// A program that starts a bash runs the file `BASH_ENV` names before
    /// that bash's own script, which the line does not show, and is unknown
    /// with the reason that the same line writes it when it does: a shell,
    /// and any program that may start one (`make` runs its recipes with the
    /// `SHELL` of its makefile, a script with a `#!/bin/bash` line, `git`
    /// its hooks). A POSIX `sh` runs the file `ENV` names the same way
    /// ([`startup::SH_SHELLS`]), when it may be interactive (see
    /// [`interactive`]). What starts nothing is a builtin that only prints,
    /// tests or sets a variable ([`STARTS_NOTHING`]), a program that starts
    /// no shell ([`STARTS_NO_SHELL`], see [`starts_no_shell`]), and in
    /// PowerShell and cmd a cmdlet or a built-in command (but `start` and
    /// `call`, which run a program); `key` is `None` for a program only
    /// known when it runs. A file that is the null device runs nothing.
    pub(super) fn startup_then_run(&mut self, at: usize, unit: &Unit, key: Option<&str>) {
        if (unit.startup.is_empty() && self.split.startup.is_empty())
            || key.is_some_and(|key| STARTS_NOTHING.contains(&key))
            || (!self.respelled && starts_no_shell(unit))
        {
            return;
        }
        let own = match unit.shell {
            Shell::Posix => false,
            Shell::PowerShell => key
                .is_some_and(|key| crate::powershell::is_cmdlet(crate::powershell::canonical(key))),
            Shell::Cmd => key.is_some_and(|key| {
                !matches!(key, "start" | "call") && crate::cmd::is_built_in(key)
            }),
        };
        if own {
            return;
        }
        // The files the line sets for every shell it starts count wherever
        // the unit sits, as the files it writes do: an assignment is read
        // where it is written, and a trap action, the next pass of a loop or
        // a function body runs after it.
        // One finding of a file the line does not show says it of the unit:
        // a line may set many, and start many shells.
        let mut unshown = false;
        for entry in unit.startup.iter().chain(self.split.startup.iter()) {
            if entry.sh_only
                && !key.is_some_and(|key| startup::SH_SHELLS.contains(&key) && interactive(unit))
            {
                continue;
            }
            // `BASH_ENV=/dev/stdin` is the shell's input run as a script, as
            // `bash /dev/stdin` is.
            if entry.file.known().is_some_and(is_stdin) {
                self.reads(unit, Reads::Shell);
                continue;
            }
            // `BASH_ENV=/dev/fd/3 bash -c true 3< x` runs the file the line
            // opens on the descriptor.
            if let Some(number) = entry
                .file
                .known()
                .and_then(|file| path::descriptor(file, unit.shell))
            {
                self.runs_descriptor(at, unit, &entry.file, number, Reads::Shell);
                continue;
            }
            if entry
                .file
                .known()
                .is_some_and(|file| path::null_device(file, Shell::Posix))
            {
                continue;
            }
            let before = self.found.len();
            self.runs_written(unit, &entry.file, unit.dir.as_deref());
            // A name an expansion made (`$PWD/e.sh`) is the file where the
            // line assigned it, whatever folder the shell runs from.
            if entry.expanded && entry.assigned.as_deref() != unit.dir.as_deref() {
                self.runs_written(unit, &entry.file, entry.assigned.as_deref());
            }
            if self.found.len() == before && !unshown {
                unshown = true;
                self.add(
                    Rule::Unknown,
                    "starts a shell that first runs a file the line does not show",
                    Some(&entry.file),
                );
            }
        }
    }

    /// `unit` runs `script`, from `dir`: say so when the line writes it, or
    /// may. From where `unit` runs, it is also judged from every other folder
    /// the line may be in then (see [`Unit::elsewhere`] and
    /// [`Unit::stayed`]): a `cd` that may not have run, or failed, after the
    /// line wrote the file, may have left it where the file is.
    fn runs_written(&mut self, unit: &Unit, script: &Arg, dir: Option<&Arg>) {
        let (others, stayed): (&[Dir], &[Dir]) = if dir == unit.dir.as_deref() {
            (&unit.elsewhere, &unit.stayed)
        } else {
            (&[], &[])
        };
        for from in
            std::iter::once(dir).chain(others.iter().chain(stayed.iter()).map(Option::as_deref))
        {
            let before = self.found.len();
            self.runs_written_from(unit, script, from);
            if self.found.len() != before {
                return;
            }
        }
    }

    /// `unit` runs `script`, with the line in `dir`: say so when the line
    /// writes it, or may.
    fn runs_written_from(&mut self, unit: &Unit, script: &Arg, dir: Option<&Arg>) {
        // A script path the guard cannot place (after a `cd` to somewhere
        // unknown, or on a drive whose directory is) may be the one the line
        // writes; a line that writes nothing has no script to be.
        if (!self.written.is_empty() || self.unplaced_write)
            && path::within(dir, script, unit.shell).is_unknown()
        {
            self.add(
                Rule::Unknown,
                "runs a script only known when it runs",
                Some(script),
            );
            return;
        }
        if script
            .known()
            .is_some_and(|text| self.pattern_written(dir, text, unit.shell))
        {
            self.add_run_written(script);
            return;
        }
        let Some(wanted) = self.resolver.file_key(dir, script, unit.shell) else {
            return;
        };
        if self.written.contains(&wanted) {
            self.add_run_written(script);
        }
    }
}
