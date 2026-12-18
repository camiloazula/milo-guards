//! The rules about what a line runs. They judge a file it writes and then
//! runs, a program it runs from outside the workspace, and the script a shell or
//! interpreter runs.

use std::borrow::Cow;
use std::collections::HashMap;

use milo_guards_core::reasons::UNSEEN_SCRIPT;

use super::loads::{preloaded, ruby_path, LOADS_OUTSIDE, SCRIPT_OUTSIDE};
use super::{interactive, settings, starts_no_shell, Checker, WINDOWS_EXTENSIONS};
use crate::finding_message::Message;
use crate::launch::{
    after_run, cluster, fish_codes, is_interpreter, is_ruby, is_shell, is_stdin,
    loads_ruby_libraries, long_option, options, own_args, powershell_file, single_dash, uv_script,
    Dashed, FishCodes, ShellFamily, BUN_VALUES, DENO_VALUES,
};
use crate::path::{Access, Place};
use crate::powershell::Params;
use crate::programs::builtins::STARTS_NOTHING;
use crate::programs::downloaders::separators;
use crate::unit::{Arg, Dir, InputReader, Scope, Split, Unit};
use crate::{path, shell_startup, Rule, Shell};

/// The script a shell or interpreter runs from a file. It is its first operand
/// after its options and their values. It is `None` for a module (`python -m`).
fn script_operands<'a>(key: &str, args: &'a [Arg], shell: Shell) -> Vec<Cow<'a, Arg>> {
    if is_shell(key) {
        return shell_scripts(key, args);
    }
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args);
    }
    script_operand(key, args, shell).into_iter().collect()
}

/// The script an interpreter runs, or a shell's. A shell's is read by the
/// reading that takes no word for a letter it does not know (see [`shell_scripts`]).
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

/// The script a POSIX shell runs from a file, or a `-c` path's program. That
/// program is what a `-c` string runs when the string is a path (`bash -c /opt/x.sh`).
/// It is the first operand after the options. A shell given `-c` runs the string,
/// and one given `-s` reads what to run from its input. Neither runs a file. The
/// words a cluster of flags takes are the shell's (see [`cluster`]). fish runs
/// each command it is given.
fn shell_scripts<'a>(key: &str, args: &'a [Arg]) -> Vec<Cow<'a, Arg>> {
    if ShellFamily::of(key) == Some(ShellFamily::Fish) {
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

/// Whether `path`, a program a unit runs by its path, is a script.
///
/// - In PowerShell: `.ps1`, `.psm1`, `.bat` or `.cmd`. Run by `&` or `.`, a
///   path with no extension is one too.
/// - In cmd: `.bat` or `.cmd`.
///
/// A program (`.exe`, `.com`) is not a script, nor is a file of another kind.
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
        None => unit.form.called,
    }
}

/// The program the command line `text` starts, unquoted, when it is a path. It
/// is the first word after any variable assignments and after any words that
/// start another command (`exec`, `command`, `nohup`).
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

/// Whether code in a temporary folder is the line's own. A script run from
/// outside the workspace is not.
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
    /// A folder given as an argument is one of the workspace. It is not one that
    /// holds it (`..`).
    Folder,
}

/// The script files `key` runs, and what to say of one outside the workspace.
/// The program `key` is one of PowerShell's ways to run a file.
fn script_files(unit: &Unit, key: &str) -> (Vec<Arg>, &'static str) {
    match key {
        "powershell" | "pwsh" => (
            powershell_file(&unit.args).into_iter().collect(),
            SCRIPT_OUTSIDE,
        ),
        "invoke-command" | "start-job" | "start-threadjob" if unit.shell == Shell::PowerShell => {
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
    }
}

/// The folders a list names, split at `separator`. A dynamic list stands for
/// itself.
fn split_list(list: Arg, separator: char) -> Vec<Arg> {
    match list.known() {
        Some(text) => text
            .split(separator)
            .filter(|part| !part.is_empty())
            .map(|part| Arg::Known(part.to_string()))
            .collect(),
        None => vec![list],
    }
}

/// What a script run by its path from outside the workspace is held to. It
/// holds whether a temporary folder is outside too, what is said of the script,
/// and what the path names.
#[derive(Clone, Copy)]
struct Outside {
    temp: TempFolders,
    why: &'static str,
    kind: PathKind,
}

impl Checker<'_> {
    /// A shell or interpreter that runs a script the same line writes. What
    /// that script does is not in the line.
    ///
    /// PowerShell runs a file by `-File`. So does `pwsh` when its first word is
    /// not a parameter. PowerShell also runs one by `Invoke-Command -FilePath`,
    /// and `Start-Job` and `Start-ThreadJob` take it the same way. A name with
    /// no extension may be the `.ps1` PowerShell tries first.
    pub(super) fn judge_write_then_run(&mut self, at: usize, unit: &Unit, key: &str) {
        self.judge_ruby_folders(unit, key);
        self.judge_ruby_tool_loads(unit, key);
        let (files, why) = script_files(unit, key);
        if !files.is_empty() {
            self.judge_run_files(unit, &files, why);
            return;
        }
        let runner = is_shell(key)
            || is_interpreter(key)
            || key == "uv"
            || (unit.shell == Shell::Posix && matches!(key, "source" | "."));
        if runner {
            self.judge_run_scripts(at, unit, key);
        }
    }

    /// Judges `path`, a file or folder code is loaded from, as unseen code. The
    /// line does not show that code. The workspace's own is the exception, and a
    /// temporary folder does not count as the workspace's own.
    fn judge_loads_from(&mut self, unit: &Unit, path: &Arg, kind: PathKind) {
        self.judge_runs_outside(unit, path, TempFolders::Refused, LOADS_OUTSIDE, kind);
    }

    /// The separator of a list of folders a tool takes. It is `:` for a POSIX
    /// shell on a machine that has it, and `;` otherwise.
    fn list_separator(&self, unit: &Unit) -> char {
        if unit.shell == Shell::Posix && !self.resolver.windows_machine() {
            ':'
        } else {
            ';'
        }
    }

    /// The folder ruby's `-C`, `-X` and `-x` move to, when it is dynamic.
    fn judge_ruby_folders(&mut self, unit: &Unit, key: &str) {
        if !is_ruby(key) {
            return;
        }
        let dirs = options(key, own_args(key, &unit.args)).dirs;
        // Each moves from where the one before it landed.
        let mut landed: Option<Arg> = None;
        for (at, dir) in dirs.iter().enumerate() {
            if at >= crate::launch::MOST_MOVES {
                self.add_finding(Rule::Unknown, LOADS_OUTSIDE, Some(dir));
                break;
            }
            let dir = match &landed {
                Some(_) => path::within(landed.as_ref(), dir, unit.shell),
                None => dir.clone(),
            };
            if dir.known().is_none() {
                self.add_finding(Rule::Unknown, LOADS_OUTSIDE, Some(&dir));
            } else {
                self.judge_runs_outside(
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

    /// The files and folders the tools of Ruby read code from beside the script.
    /// The tools are `gem`, `rake`, `rvm`, `rbenv`, `rails`, `rspec` and `rubocop`.
    fn judge_ruby_tool_loads(&mut self, unit: &Unit, key: &str) {
        // The configuration file `gem` reads first is read as `GEMRC` is.
        if crate::launch::is_gem(key) {
            for file in crate::launch::gem_config_files(&unit.args) {
                self.judge_loads_from(unit, &file, PathKind::Folder);
            }
        }
        self.judge_rake_loads(unit, key);
        // `rvm in DIR do CMD` reads the `.rvmrc` of DIR, which is a script.
        if key == "rvm" {
            if let Some(dir) = crate::launch::rvm_in(&unit.args) {
                self.judge_loads_from(unit, &dir, PathKind::Folder);
            }
        }
        // A gem given by its file is unpacked and its extensions built, and
        // a Ruby's definition file is a script.
        if crate::launch::is_gem(key) {
            for file in crate::launch::gem_local_files(&unit.args) {
                self.judge_loads_from(unit, &file, PathKind::File);
            }
        }
        if let Some(definition) = crate::launch::rbenv_definition(key, &unit.args) {
            self.judge_runs_outside(
                unit,
                &definition,
                TempFolders::Refused,
                SCRIPT_OUTSIDE,
                PathKind::File,
            );
        }
        // The file `rails new --rc` reads its options from.
        if let Some(file) = crate::launch::rails_rc(key, &unit.args) {
            self.judge_loads_from(unit, &file, PathKind::File);
        }
        self.judge_tool_option_loads(unit, key);
    }

    /// The files, folders and libraries rake's options name.
    fn judge_rake_loads(&mut self, unit: &Unit, key: &str) {
        let Some(args) = crate::launch::rake_arguments(key, &unit.args) else {
            return;
        };
        let read = crate::launch::rake_options(args);
        for path in read.paths {
            self.judge_loads_from(unit, &path, PathKind::Folder);
        }
        // `-g` (`--system`) loads the rakefiles of `~/.rake`.
        if read.system {
            self.add_finding(Rule::Unknown, LOADS_OUTSIDE, None);
        }
        // `NAME=VALUE` is set in rake's own environment. A variable Ruby loads
        // code through is read the way the line's own variables are. The
        // variables `TEST` and `SPEC` name the files the test tasks run.
        let windows = unit.shell != Shell::Posix || self.resolver.windows_machine();
        for (name, value) in &read.variables {
            self.judge_ruby_loader_value(unit, key, name, value, windows);
        }
        // `-R` takes a list of folders.
        let separator = self.list_separator(unit);
        for list in read.lists {
            for part in split_list(list, separator) {
                self.judge_loads_from(unit, &part, PathKind::Folder);
            }
        }
    }

    /// Judges the libraries, load paths and files of rspec's and rubocop's options.
    /// They are code the guard does not read. So are the spec files rspec runs.
    /// Each counts only where it is not the workspace's own.
    fn judge_tool_option_loads(&mut self, unit: &Unit, key: &str) {
        let Some(read) = crate::launch::tool_loads(key, &unit.args) else {
            return;
        };
        let separator = self.list_separator(unit);
        for library in read.libraries {
            // A library by name is one of the installed ones.
            if library.known().is_none_or(ruby_path) {
                self.judge_loads_from(unit, &library, PathKind::Folder);
            }
        }
        for list in read.paths {
            for part in split_list(list, separator) {
                self.judge_loads_from(unit, &part, PathKind::Folder);
            }
        }
        for place in read.places {
            self.judge_loads_from(unit, &place, PathKind::Folder);
        }
        // A folder that holds the workspace (`..`) counts as one of its own
        // projects for the tool. The tool reads the configuration and the specs
        // of the folders it walks.
        for file in read.files {
            self.judge_runs_outside(
                unit,
                &file,
                TempFolders::Allowed,
                SCRIPT_OUTSIDE,
                PathKind::Folder,
            );
        }
    }

    /// Judge the script files a command runs by `why`. A file may be one the line
    /// writes, one with an executable extension, or one outside the workspace.
    fn judge_run_files(&mut self, unit: &Unit, files: &[Arg], why: &'static str) {
        for file in files {
            let before = self.found.len();
            self.judge_runs_written(unit, file, unit.dir.as_deref());
            if self.found.len() == before {
                self.judge_extension_then_run(unit, file);
            }
            if self.found.len() == before {
                self.judge_runs_outside(unit, file, TempFolders::Allowed, why, PathKind::File);
            }
        }
    }

    /// The modules a shell or an interpreter loads first, and the scripts it runs.
    /// Each is judged as the line writes it or as outside the workspace.
    fn judge_run_scripts(&mut self, at: usize, unit: &Unit, key: &str) {
        // `node -r ./s.js main.js`: a module loaded before the script runs as
        // the script does.
        let semicolon = unit.shell != Shell::Posix || self.resolver.windows_machine();
        // After a `-C`, what is relative is from the folder it moved to.
        let moved = crate::launch::ruby_moved(key, unit);
        for module in preloaded(key, &unit.args, unit.shell, semicolon) {
            self.judge_runs_written(unit, &module, unit.dir.as_deref());
            // `ruby -r /tmp/x` and `-I /tmp -r x` load the file there, which
            // is not the workspace's own code: `-r/tmp/x` too.
            if loads_ruby_libraries(key) {
                let module = match moved {
                    Some(_) => path::within(moved.as_ref(), &module, unit.shell),
                    None => module,
                };
                self.judge_loads_from(unit, &module, PathKind::Folder);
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
                    InputReader::Shell
                } else {
                    InputReader::Interpreter
                };
                self.judge_runs_descriptor(at, unit, script, number, reads);
                continue;
            }
            let before = self.found.len();
            self.judge_runs_written(unit, script, unit.dir.as_deref());
            // `source` and `.` run the file in the shell itself, so a file
            // outside the workspace is judged as `bash FILE` judges it.
            if self.found.len() == before {
                self.judge_runs_outside(
                    unit,
                    script,
                    TempFolders::Allowed,
                    SCRIPT_OUTSIDE,
                    PathKind::File,
                );
            }
        }
    }

    /// Judges `unit`, the one at `at`, running `script`, the descriptor `number`.
    ///
    /// An example is `bash /dev/fd/3`. The descriptor holds the file that the
    /// redirect the shell uses opens on it (`3< install.sh`). Of the redirects
    /// that cover the unit, that is the one on the narrowest command or group,
    /// and of those the last. The file is judged as `bash install.sh` is. So is
    /// its input, when that is what the redirect opens.
    ///
    /// Some descriptors were opened where the line does not show, so what they
    /// hold is dynamic:
    /// - a descriptor the command does not open a file on;
    /// - one a here-document or a here-string fills;
    /// - one opened on another descriptor.
    ///
    /// What it holds is also dynamic when its file is. It is a download when
    /// the redirect is a process substitution that downloads.
    fn judge_runs_descriptor(
        &mut self,
        at: usize,
        unit: &Unit,
        script: &Arg,
        number: u64,
        reads: InputReader,
    ) {
        let split = self.split;
        let index = self
            .descriptors
            .get_or_insert_with(|| descriptor_index(split));
        // The redirect the shell uses. Of those that cover the unit, it is the
        // one on the narrowest command or group. The shell opens a group's
        // redirect first, then the command's own over it. Of those on the same
        // command or group, the last wins.
        let opened = index.get(&number).and_then(|all| {
            all.iter()
                .rev()
                .map(|at| &split.descriptor_openings()[*at])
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
            .map(|at| &split.redirects()[at])
            .filter(|redirect| redirect.input && !split.is_descriptor_reopened(number));
        let Some(redirect) = redirect else {
            self.add_finding(Rule::Unknown, UNSEEN_SCRIPT, Some(script));
            return;
        };
        let file = &redirect.target;
        let Some(text) = file.known() else {
            if split.is_download(file.text()) {
                self.add_finding(Rule::RunDownloaded, Message::run_downloaded(), None);
            } else {
                self.add_finding(Rule::Unknown, UNSEEN_SCRIPT, Some(file));
            }
            return;
        };
        if is_stdin(text) {
            self.judge_runs_its_input(unit, reads);
        } else if path::descriptor(text, unit.shell).is_some() {
            self.add_finding(Rule::Unknown, UNSEEN_SCRIPT, Some(file));
        } else {
            // The file is opened from where the shell opens the redirect: a
            // group's, before its commands move the line.
            let from: Vec<Option<&Arg>> = match opened {
                Some(opening) if !opening.from.is_empty() => {
                    opening.from.iter().map(Option::as_deref).collect()
                }
                _ => vec![unit.dir.as_deref()],
            };
            self.judge_runs_redirected_file(unit, file, from);
        }
    }

    /// Judges `unit` running the script `file` a redirect opens. It judges from
    /// each folder in `from` until one of them gives a finding.
    fn judge_runs_redirected_file(&mut self, unit: &Unit, file: &Arg, from: Vec<Option<&Arg>>) {
        let before = self.found.len();
        for dir in from {
            self.judge_runs_written(unit, file, dir);
            if self.found.len() == before {
                let scope = Scope {
                    dir,
                    hidden: unit.standing.hidden,
                };
                let outside = Outside {
                    temp: TempFolders::Allowed,
                    why: SCRIPT_OUTSIDE,
                    kind: PathKind::File,
                };
                self.judge_runs_outside_from(unit, scope, file, outside);
            }
            if self.found.len() != before {
                break;
            }
        }
    }

    /// A script run by its path from outside every workspace and temporary folder.
    ///
    /// A shell or an interpreter runs it (`bash ~/.ssh/x`, `python3
    /// /opt/x.py`). It is not the workspace's own code, which a script file in
    /// the workspace is, and the guard does not read it. A dynamic path is said
    /// so elsewhere. A library a Ruby is told to load first (`ruby -r /tmp/x`)
    /// is code the line does not show wherever it is. That includes a temporary
    /// folder (`temp` is `Refused`).
    pub(super) fn judge_runs_outside(
        &mut self,
        unit: &Unit,
        script: &Arg,
        temp: TempFolders,
        why: &'static str,
        kind: PathKind,
    ) {
        let outside = Outside { temp, why, kind };
        self.judge_runs_outside_from(unit, unit.scope(), script, outside);
    }

    /// Runs [`Self::judge_runs_outside`] for a path read from another folder. That is
    /// the folder `scope` says, not the one `unit` runs in. Such a path is a file a
    /// redirect opens. The shell opens it before its command moves the line to
    /// another folder.
    fn judge_runs_outside_from(
        &mut self,
        unit: &Unit,
        scope: Scope<'_>,
        script: &Arg,
        outside: Outside,
    ) {
        let Outside { temp, why, kind } = outside;
        let temp_ok = temp == TempFolders::Allowed;
        // An init script is judged as the program it is.
        if script.known().is_some_and(settings::is_init_script) {
            return;
        }
        let place = self.landing_of(unit.shell, scope, script, Access::Item);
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
        // A script read from the line's input is judged by the rules of the
        // input (`runs commands read from its input`, a download piped in).
        // Those rules do not read a library Ruby is told to load from the
        // input.
        let input = temp_ok
            && matches!(
                script.known(),
                Some("/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
            );
        if !ours && !input {
            self.add_finding(Rule::Unknown, why, Some(script));
        }
    }

    /// A program started by a path, checked against the files the line writes.
    ///
    /// A path (`./x.sh`, `x/run`, `/tmp/x`) runs that file as the program, as
    /// `sh x.sh` runs it. So it is checked against the files the line writes
    /// the same way. A bare name is looked up in `PATH`, not in the folder, so
    /// it is not a file the line wrote.
    ///
    /// cmd looks in the working folder first. So a bare name there is the file
    /// when the line writes one of that name. It is not judged when it cannot
    /// be placed: `dir` and `echo` are programs of cmd, not files.
    ///
    /// For a Windows shell, a name with no extension may be the file with one
    /// of the executable extensions (`a` runs `a.bat`). PowerShell also tries
    /// `a.ps1` first.
    ///
    /// A script the shell runs by its path, from outside the workspace, is
    /// unknown, as one `powershell -File` is given is. The same holds when
    /// PowerShell's `&` or `.` runs it. Such a script is:
    /// - a path to a `.ps1`, `.psm1`, `.bat` or `.cmd`, however it is run;
    /// - a path with no extension run by `&` or `.`;
    /// - in cmd, a path to a `.bat` or `.cmd`.
    ///
    /// A program (`.exe`) outside the workspace is not judged, as `/opt/x` is
    /// not in a POSIX shell.
    pub(super) fn judge_program_then_run(&mut self, unit: &Unit) {
        let Some(program) = unit.program.known() else {
            return;
        };
        let by_path = program.contains(separators(unit.shell));
        if !by_path && unit.shell != Shell::Cmd {
            return;
        }
        let before = self.found.len();
        if by_path {
            self.judge_runs_written(unit, &unit.program, unit.dir.as_deref());
            if self.found.len() != before {
                return;
            }
        } else if self.writes_named_file(unit, program) {
            self.add_run_written_finding(&unit.program);
            return;
        }
        self.judge_extension_then_run(unit, &unit.program);
        // A script run by its path from outside the workspace is judged as
        // `powershell -File` judges it.
        if by_path && self.found.len() == before && runs_as_script(unit, program) {
            self.judge_runs_outside(
                unit,
                &unit.program,
                TempFolders::Allowed,
                SCRIPT_OUTSIDE,
                PathKind::File,
            );
        }
    }

    /// Judges `script`, a name with no extension, run on a Windows shell. It may
    /// be the file the line writes with one of the executable extensions. PowerShell
    /// tries `.ps1` first.
    fn judge_extension_then_run(&mut self, unit: &Unit, script: &Arg) {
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
            .any(|extension| self.writes_named_file(unit, &format!("{name}{extension}")))
        {
            self.add_run_written_finding(script);
        }
    }

    /// Whether the line writes the file `name` names, from any folder `unit` may
    /// run in. That is where `unit` runs, or any other folder the line may be in
    /// then (see [`Unit::elsewhere`] and [`Unit::stayed`]).
    fn writes_named_file(&self, unit: &Unit, name: &str) -> bool {
        std::iter::once(unit.dir.as_deref())
            .chain(unit.elsewhere.iter().map(Option::as_deref))
            .chain(unit.stayed.iter().map(Option::as_deref))
            .any(|dir| {
                self.may_write_by_pattern(dir, name, unit.shell)
                    || self
                        .resolver
                        .file_key(dir, &Arg::Known(name.to_string()), unit.shell)
                        .is_some_and(|wanted| self.written.contains(&wanted))
            })
    }

    fn add_run_written_finding(&mut self, script: &Arg) {
        self.add_finding(
            Rule::Unknown,
            "runs a script the same line writes",
            Some(script),
        );
    }

    /// A program that starts a bash runs the file `BASH_ENV` names first.
    ///
    /// That file runs before the bash's own script, and the line does not show
    /// it. The unit is unknown, with the reason that the same line writes the
    /// file when it does. Such a program is a shell, or any program that may
    /// start one:
    ///
    /// - `make` runs its recipes with the `SHELL` of its makefile.
    /// - A script may have a `#!/bin/bash` line.
    /// - `git` runs its hooks.
    ///
    /// A POSIX `sh` runs the file `ENV` names the same way
    /// ([`shell_startup::SH_SHELLS`]), when it may be interactive (see
    /// [`interactive`]).
    ///
    /// These start nothing:
    /// - a builtin that only prints, tests or sets a variable
    ///   ([`STARTS_NOTHING`]);
    /// - a program that starts no shell ([`STARTS_NO_SHELL`], see
    ///   [`starts_no_shell`]);
    /// - in PowerShell and cmd, a cmdlet or a built-in command, but not
    ///   `start` and `call`, which run a program.
    ///
    /// `key` is `None` for a dynamic program. A file that is the null device
    /// runs nothing.
    pub(super) fn judge_startup_then_run(&mut self, at: usize, unit: &Unit, key: Option<&str>) {
        if (unit.startup.is_empty() && self.split.startup_files().is_empty())
            || key.is_some_and(|key| STARTS_NOTHING.contains(&key))
            || (!self.respelled && starts_no_shell(unit))
        {
            return;
        }
        if shell_own(unit.shell, key) {
            return;
        }
        // The files the line sets for every shell it starts count wherever the
        // unit sits, as the files it writes do. An assignment is read where it
        // is written, and a trap action, the next pass of a loop or a function
        // body runs after it.
        // One finding of a file the line does not show says it of the unit:
        // a line may set many, and start many shells.
        let mut unshown = false;
        for entry in unit.startup.iter().chain(self.split.startup_files().iter()) {
            if entry.sh_only
                && !key
                    .is_some_and(|key| shell_startup::SH_SHELLS.contains(&key) && interactive(unit))
            {
                continue;
            }
            // `BASH_ENV=/dev/stdin` is the shell's input run as a script, as
            // `bash /dev/stdin` is.
            if entry.file.known().is_some_and(is_stdin) {
                self.judge_runs_its_input(unit, InputReader::Shell);
                continue;
            }
            // `BASH_ENV=/dev/fd/3 bash -c true 3< x` runs the file the line
            // opens on the descriptor.
            if let Some(number) = entry
                .file
                .known()
                .and_then(|file| path::descriptor(file, unit.shell))
            {
                self.judge_runs_descriptor(at, unit, &entry.file, number, InputReader::Shell);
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
            self.judge_runs_written(unit, &entry.file, unit.dir.as_deref());
            // A name an expansion made (`$PWD/e.sh`) is the file where the
            // line assigned it, whatever folder the shell runs from.
            if entry.expanded && entry.assigned.as_deref() != unit.dir.as_deref() {
                self.judge_runs_written(unit, &entry.file, entry.assigned.as_deref());
            }
            if self.found.len() == before && !unshown {
                unshown = true;
                self.add_finding(
                    Rule::Unknown,
                    "starts a shell that first runs a file the line does not show",
                    Some(&entry.file),
                );
            }
        }
    }

    /// Judges `unit` running `script` from `dir` against what the line writes.
    ///
    /// It says so when the line writes the script, or may. From where `unit`
    /// runs, it is also judged from every other folder the line may be in then
    /// (see [`Unit::elsewhere`] and [`Unit::stayed`]). A `cd` after the line
    /// wrote the file may not have run, or may have failed. Either may have
    /// left the line where the file is.
    fn judge_runs_written(&mut self, unit: &Unit, script: &Arg, dir: Option<&Arg>) {
        let (others, stayed): (&[Dir], &[Dir]) = if dir == unit.dir.as_deref() {
            (&unit.elsewhere, &unit.stayed)
        } else {
            (&[], &[])
        };
        for from in
            std::iter::once(dir).chain(others.iter().chain(stayed.iter()).map(Option::as_deref))
        {
            let before = self.found.len();
            self.judge_runs_written_from(unit, script, from);
            if self.found.len() != before {
                return;
            }
        }
    }

    /// Judges `unit` running `script`, with the line in `dir`. It says so when
    /// the line writes the script, or may.
    fn judge_runs_written_from(&mut self, unit: &Unit, script: &Arg, dir: Option<&Arg>) {
        // A script path the guard cannot place may be the one the line writes.
        // The path cannot be placed after a `cd` to somewhere unknown, or on a
        // drive whose current folder is unknown. A line that writes nothing has
        // no script it could be.
        if (!self.written.is_empty() || self.unplaced_write)
            && path::within(dir, script, unit.shell).is_unknown()
        {
            self.add_finding(Rule::Unknown, UNSEEN_SCRIPT, Some(script));
            return;
        }
        if script
            .known()
            .is_some_and(|text| self.may_write_by_pattern(dir, text, unit.shell))
        {
            self.add_run_written_finding(script);
            return;
        }
        let Some(wanted) = self.resolver.file_key(dir, script, unit.shell) else {
            return;
        };
        if self.written.contains(&wanted) {
            self.add_run_written_finding(script);
        }
    }
}

/// Whether `key` is a cmdlet or a built-in command of `shell` itself. Such a
/// command starts no shell. cmd's `start` and `call` run a program, so they are
/// not.
fn shell_own(shell: Shell, key: Option<&str>) -> bool {
    match shell {
        Shell::Posix => false,
        Shell::PowerShell => {
            key.is_some_and(|key| crate::powershell::is_cmdlet(crate::powershell::canonical(key)))
        }
        Shell::Cmd => {
            key.is_some_and(|key| !matches!(key, "start" | "call") && crate::cmd::is_built_in(key))
        }
    }
}

/// The redirects that open each descriptor, by number. For each command or
/// group and width, it holds the last one, in line order.
fn descriptor_index(split: &Split) -> HashMap<u64, Vec<usize>> {
    let mut last: HashMap<u64, HashMap<(usize, usize, usize), usize>> = HashMap::new();
    for (at, opening) in split.descriptor_openings().iter().enumerate() {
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
}
