//! The rules about code a line runs that it does not show: git's own
//! commands and config, awk, expect, `AppleScript`, compiled .NET.

use super::hedged;
use super::Checker;
use crate::launch::{git_global, git_long, is_submodule, Global, Unread};
use crate::path::{pattern_folder, within, Access, Place};
use crate::said::Said;
use crate::unit::{
    self, could_be, has_flag, may_be_option, may_split, operands, unknown_start, Arg, Flagged,
    Unit, GIT_CONFIG_COUNT, GIT_CONFIG_PARAMETERS, GIT_TEMPLATE_DIR,
};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use std::collections::BTreeMap;

impl Checker<'_> {
    /// Git, and code run through awk, expect, `AppleScript` or .NET.
    pub(super) fn code(&mut self, unit: &Unit, key: &str) {
        let shell = unit.shell;
        match key {
            // Git.
            "git" => {
                self.git(unit);
                self.git_work_tree(unit);
            }
            // The programs git runs and is run as, by the name of a file
            // (`git-upload-pack`, `git-receive-pack`), read the same config.
            key if key.starts_with("git-") => {
                self.git_config_files(unit);
                self.git_repository(unit, &[], &[]);
                self.git_exec_path(unit, &[]);
            }

            // Code the guard does not read.
            "add-type" => self.add(Rule::Unknown, "compiles and loads code", None),
            "expect" if shell == Shell::Posix => {
                self.add(
                    Rule::Unknown,
                    "runs expect code the guard does not read",
                    None,
                );
            }
            "awk" | "gawk" | "mawk" | "nawk" => self.awk(unit),
            // Programs that install a git hook, which runs code at every
            // later commit, or rewrite the config of one.
            "pre-commit" | "prek" => self.pre_commit(unit, &unit.args),
            // `python3 -m pre_commit install` is `pre-commit install`.
            key if crate::launch::is_python(key) => {
                let args = unit.args.as_slice();
                let module = args.iter().position(|arg| arg.known() == Some("-m"));
                if let Some(at) =
                    module.filter(|at| args.get(at + 1).and_then(Arg::known) == Some("pre_commit"))
                {
                    self.pre_commit(unit, &args[at + 2..]);
                }
            }
            "husky" => self.husky(unit),
            "lefthook" => {
                let installs = unit
                    .args
                    .iter()
                    .find_map(|arg| arg.known().filter(|text| !text.starts_with('-')))
                    .is_some_and(|sub| matches!(sub, "install" | "add"));
                if installs {
                    self.installs_hooks(unit, ".git/hooks");
                }
            }
            "simple-git-hooks" => {
                let help = unit
                    .args
                    .iter()
                    .filter_map(Arg::known)
                    .any(|text| matches!(text, "-h" | "--help" | "-v" | "--version"));
                if !help {
                    self.installs_hooks(unit, ".git/hooks");
                }
            }
            // A function of a library rundll32 runs is native code; the ones
            // that start a program are read as launchers (`launch`), and a
            // function known to do nothing else is let through.
            "rundll32" if !rundll32_harmless(&unit.args) => {
                self.add(Rule::Unknown, "runs code from a library", unit.args.first());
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
                    self.add(Rule::Unknown, "runs code from a library", program);
                }
            }
            // NirSoft's nircmd does what its own commands say: some change the
            // registry, delete a file, or shut the computer down.
            "nircmd" | "nircmdc" => self.nircmd(unit),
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
                self.add(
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
                        self.write(shell, unit.scope(), file, "writes to");
                    }
                }
            }
            "invoke-history" if shell == Shell::PowerShell => {
                self.add(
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
                    self.write(shell, unit.scope(), file, "edits");
                }
            }
            "sudo" => {
                if let Some(files) = crate::launch::sudo_edits(&unit.args) {
                    for file in files {
                        self.write(shell, unit.scope(), file, "edits");
                    }
                }
            }
            "osascript" => self.add(
                Rule::Unknown,
                "runs AppleScript the guard does not read",
                None,
            ),
            _ => {}
        }
    }

    /// The commands of nircmd that change the machine themselves: the
    /// registry (`regdelkey`, `regdelval`, `regsetval`), a file it fills and
    /// deletes (`filldelete`), and `exitwin`, which shuts the computer down,
    /// restarts it or logs off. Its commands that run a program are read as
    /// launchers.
    fn nircmd(&mut self, unit: &Unit) {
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
                self.add(Rule::SystemSettings, "changes the registry", args.get(1));
            }
            "filldelete" => {
                let files: Vec<&Arg> = args.iter().skip(1).collect();
                self.delete(unit, &files, "deletes");
            }
            "exitwin" => self.add(
                Rule::StopSystem,
                "shuts the computer down or restarts it",
                None,
            ),
            _ => {}
        }
    }

    /// `pre-commit` (and `prek`, which reads the same commands): `install`
    /// writes the git hook of each `-t` (`--hook-type`), `pre-commit` when
    /// none is given, as a write of `.git/hooks/<type>` is judged, since the
    /// hook runs code at every later commit; `init-templatedir DIR` writes
    /// the hooks of the repositories git makes from `DIR`; `autoupdate` and
    /// `migrate-config` rewrite the config (`-c`, `--config`, or
    /// `.pre-commit-config.yaml`), the first from the network, as a write of
    /// it is judged. `run` and the others write neither.
    /// `try-repo REPO` clones a repository of hooks and runs them: a script
    /// it downloads when the repository is remote, code the guard does not
    /// read when it is a folder.
    fn pre_commit(&mut self, unit: &Unit, args: &[Arg]) {
        let values = |names: &[&str]| -> Vec<Arg> {
            let mut found = Vec::new();
            let mut iter = args.iter();
            while let Some(arg) = iter.next() {
                let Some(text) = arg.known() else { continue };
                if text == "--" {
                    break;
                }
                for name in names {
                    if text == *name {
                        found.extend(iter.clone().next().cloned());
                    } else if let Some(value) = text
                        .strip_prefix(name)
                        .filter(|_| name.starts_with("--"))
                        .and_then(|rest| rest.strip_prefix('='))
                    {
                        found.push(Arg::Known(value.to_string()));
                    }
                }
            }
            found
        };
        const VALUED: [&str; 4] = ["-c", "--config", "-t", "--hook-type"];
        let mut operands = Vec::new();
        let mut at = 0;
        while let Some(arg) = args.get(at) {
            at += 1;
            match arg.known() {
                Some(text) if VALUED.contains(&text) => at += 1,
                Some(text) if text.starts_with('-') => {}
                _ => operands.push(arg),
            }
        }
        let Some(sub) = operands.first().and_then(|arg| arg.known()) else {
            return;
        };
        match sub {
            "install" => {
                let types = values(&["-t", "--hook-type"]);
                if types.is_empty() {
                    self.installs_hooks(unit, ".git/hooks/pre-commit");
                }
                for kind in types {
                    match kind.known() {
                        Some(name) => self.installs_hooks(unit, &format!(".git/hooks/{name}")),
                        None => self.write(unit.shell, unit.scope(), &kind, "writes to"),
                    }
                }
            }
            "init-templatedir" | "init-template-dir" => {
                if let Some(dir) = operands.get(1) {
                    let hook = match dir.known() {
                        Some(dir) => Arg::Known(format!("{dir}/hooks/pre-commit")),
                        None => (*dir).clone(),
                    };
                    self.write(unit.shell, unit.scope(), &hook, "writes to");
                }
            }
            "try-repo" => match operands.get(1).map(|repo| repo.known()) {
                Some(Some(repo)) if !remote_repository(repo) => {
                    self.add(Rule::Unknown, "runs code the guard does not read", None);
                }
                Some(_) => self.add(Rule::RunDownloaded, Said::downloaded_script(), None),
                None => {}
            },
            "autoupdate" | "migrate-config" => {
                let configs = values(&["-c", "--config"]);
                if configs.is_empty() {
                    let config = Arg::Known(".pre-commit-config.yaml".to_string());
                    self.write(unit.shell, unit.scope(), &config, "writes to");
                }
                for config in configs {
                    self.write(unit.shell, unit.scope(), &config, "writes to");
                }
            }
            _ => {}
        }
    }

    /// `husky` (alone, `install`, or `init`) sets `core.hooksPath` to the
    /// folder of hooks it makes, as `git config core.hooksPath` does: git
    /// runs what is there at every later commit.
    fn husky(&mut self, unit: &Unit) {
        let sub = unit
            .args
            .iter()
            .find(|arg| arg.known().is_none_or(|text| !text.starts_with('-')));
        let sets = match sub.map(Arg::known) {
            None => !unit
                .args
                .iter()
                .filter_map(Arg::known)
                .any(|text| matches!(text, "-h" | "--help" | "-v" | "--version")),
            Some(Some(sub)) => matches!(sub, "install" | "init"),
            // A subcommand only known when it runs may be one that does.
            Some(None) => true,
        };
        if sets {
            self.add(
                Rule::SystemSettings,
                "sets git config that runs a program",
                None,
            );
        }
    }

    /// A program that writes the git hooks under `hooks` (a hook or the
    /// folder of them, from where it runs), as a write there is judged.
    ///
    /// The program finds the repository's `.git` by going up from where it
    /// runs, so from inside a workspace folder the hooks are the
    /// workspace's own, at its top (`cd src && pre-commit install`);
    /// anywhere else they are read from where it runs.
    fn installs_hooks(&mut self, unit: &Unit, hooks: &str) {
        let here = Arg::Known(".".to_string());
        let hooks = match self
            .resolver
            .workspace_of(unit.dir.as_deref(), &here, unit.shell)
        {
            Some(top) => {
                let separator = if unit.shell == Shell::Posix && top.text().starts_with('/') {
                    "/"
                } else {
                    "\\"
                };
                let rest = if separator == "/" {
                    hooks.to_string()
                } else {
                    hooks.replace('/', "\\")
                };
                Arg::Known(format!("{}{separator}{rest}", top.text()))
            }
            None => Arg::Known(hooks.to_string()),
        };
        self.write(unit.shell, unit.scope(), &hooks, "writes to");
    }

    /// awk code that runs commands (`system(…)`, a pipe) or writes files
    /// (`print > "f"`) is risky; so is code the guard cannot read (`-f script`,
    /// a library `-i` or `@include` loads, a variable), and so is a shared
    /// library `-l` or `@load` loads, native code whatever its name. gawk's
    /// `inplace` library (`-i inplace`) edits each file awk reads, so each
    /// is a write, as is the file `-o`, `-p` or `-d` is given. The options
    /// are read as gawk's `getopt_long` reads them (see [`awk_options`]).
    fn awk(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let read = awk_options(args);
        let mut programs: Vec<Value<'_>> = Vec::new();
        let mut file = false;
        let mut libraries: Vec<Library<'_>> = Vec::new();
        // A shared library `-l` or `@load` loads, with the word that names
        // it when that is only known when it runs.
        let mut extension: Option<Option<&Arg>> = None;
        for &(name, value) in &read.options {
            match name {
                "file" | "exec" => file = true,
                "load" => {
                    let unread = match value {
                        Some(Value::Word(arg)) if arg.known().is_none() => Some(arg),
                        _ => None,
                    };
                    extension = Some(extension.flatten().or(unread));
                }
                "source" => programs.extend(value),
                "include" => libraries.push(value.map_or(Library::Other, library)),
                "dump-variables" | "pretty-print" | "profile" => {
                    if let Some(value) = value {
                        self.write(unit.shell, unit.scope(), &value.arg(), "writes to");
                    }
                }
                _ => {}
            }
        }
        if let Some(arg) = read.unread {
            self.add(
                Rule::Unknown,
                "gives awk an option the guard does not read",
                Some(arg),
            );
        }
        let mut operands = args.get(read.end..).unwrap_or_default();
        if programs.is_empty() && !file {
            if let Some((program, rest)) = operands.split_first() {
                programs.push(Value::Word(program));
                operands = rest;
            }
        }
        if file {
            self.add(
                Rule::Unknown,
                "runs an awk script the guard does not read",
                None,
            );
        }
        for program in programs {
            match program.known() {
                Some(code) => {
                    if awk_runs_commands(code) {
                        self.add(
                            Rule::Unknown,
                            "runs commands or writes files from awk code",
                            None,
                        );
                    }
                    for directive in directives(code) {
                        match directive {
                            Directive::Include(library) => libraries.push(library),
                            Directive::Load => extension = Some(extension.flatten()),
                        }
                    }
                }
                None => self.add(
                    Rule::Unknown,
                    "runs awk code only known when it runs",
                    Some(&program.arg()),
                ),
            }
        }
        if let Some(arg) = extension {
            self.add(
                Rule::Unknown,
                "loads an awk extension the guard does not read",
                arg,
            );
        }
        if libraries.iter().any(|library| *library != Library::InPlace) {
            self.add(
                Rule::Unknown,
                "runs an awk script the guard does not read",
                libraries.iter().find_map(|library| match library {
                    Library::Unread(arg) => Some(*arg),
                    _ => None,
                }),
            );
        }
        let in_place = if libraries.contains(&Library::InPlace) {
            Flagged::Written
        } else if libraries
            .iter()
            .any(|library| matches!(library, Library::Unread(_)))
        {
            Flagged::Unread
        } else {
            Flagged::Absent
        };
        // Each file awk reads, but `-` (its input) and an assignment
        // (`x=1`), which it reads as one.
        self.flagged(in_place, |checker| {
            for operand in operands.iter().filter(|operand| {
                !operand
                    .known()
                    .is_some_and(|text| text == "-" || assigns(text))
            }) {
                checker.write(unit.shell, unit.scope(), operand, "edits");
            }
        });
    }

    /// The config `git clone -c` (`--config`, also `--config=…`, and any start
    /// of its name, see [`git_long`]) gives the new repository, read as
    /// `git -c` is: one whose value git runs is `unknown`, "runs a command
    /// through git config", and one only known when it runs is unless its key
    /// is one git only records.
    fn clone_config(&mut self, rest: &[Arg], shell: Shell) {
        let mut iter = rest.iter();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else {
                // `--config=$VALUE` and `-c$VALUE`: the value is only known
                // when it runs, as the next word's is.
                let joined = unit::unknown_joined(arg, |name| git_long(name, "config"))
                    .or_else(|| unit::unknown_attached(arg, |c| c == 'c', "obju"));
                if let Some(value) = joined {
                    self.unread_config(&value, shell);
                }
                continue;
            };
            if text == "--" {
                break;
            }
            // `--config` is any start of it git takes (`--con`, `--conf`).
            let value = if text == "-c" || (git_long(text, "config") && !text.contains('=')) {
                iter.next().cloned()
            } else {
                text.split_once('=')
                    .filter(|(name, _)| git_long(name, "config"))
                    .map(|(_, value)| value)
                    .or_else(|| text.strip_prefix("-c").filter(|value| !value.is_empty()))
                    .map(|value| Arg::Known(value.to_string()))
            };
            let Some(value) = value else { continue };
            match value.known() {
                Some(config) if config_executes(config) => {
                    self.add(Rule::Unknown, "runs a command through git config", None);
                }
                Some(_) => {}
                None => self.unread_config(&value, shell),
            }
        }
    }

    /// The folder `git clone` or `git init` copies into the new repository,
    /// its hooks with it: git runs them at the end of a clone and at a later
    /// commit. It is the `--template` the line gives, else the
    /// `GIT_TEMPLATE_DIR` it gives, else the `init.templateDir` of `git -c`
    /// (the last one) and of git's environment config (each value it may
    /// hold, see [`environment_config`]); clone's own `-c` is read after the
    /// copy, so it is no template. A variable holds any value the line may
    /// have given it (see [`template_variable`]), and, when none is sure, may
    /// be unset, so the config is read too. A folder in a workspace is the
    /// workspace's own, as a script there is; one outside, or only known when
    /// it runs, is `unknown`. None, written as an empty value, copies
    /// nothing.
    fn template_hooks(
        &mut self,
        unit: &Unit,
        (sub, repository): (&str, Option<&Arg>),
        rest: &[Arg],
        (given, environment): (&[&str], &[&str]),
    ) {
        let mut found: Vec<(Arg, Option<&Arg>)> = Vec::new();
        if let Some(option) = template_option(rest) {
            found.push(option);
        } else {
            let variable = template_variable(unit);
            found.extend(
                variable
                    .values
                    .iter()
                    .map(|&value| (value.clone(), Some(value))),
            );
            if variable.past {
                found.push((Arg::Unknown(GIT_TEMPLATE_DIR.to_string()), None));
            }
            if variable.unset {
                let given = given
                    .iter()
                    .rev()
                    .find_map(|config| template_config(config));
                let environment = environment
                    .iter()
                    .filter_map(|config| template_config(config));
                found.extend(
                    given
                        .into_iter()
                        .chain(environment)
                        .map(|value| (Arg::Known(value.to_string()), None)),
                );
            }
        }
        // A relative folder is from where `git -C` moves it to.
        let moved = repository.map(|folder| within(unit.dir.as_deref(), folder, unit.shell));
        let outside = found.iter().find(|(value, _)| match value {
            Arg::Known(text) if text.is_empty() => false,
            Arg::Known(_) => self
                .resolver
                .workspace_of(moved.as_ref().or(unit.dir.as_deref()), value, unit.shell)
                .is_none(),
            _ => true,
        });
        if let Some(&(_, target)) = outside {
            let said = if sub == "clone" {
                "runs a command through a template's hooks"
            } else {
                "installs a template's hooks"
            };
            self.add(Rule::Unknown, said, target);
        }
    }

    /// The file of config the line points git at, or the folder it looks
    /// for one in, is config the guard does not read, which can run a
    /// command as `-c` can (`core.fsmonitor`, `core.pager`, an alias,
    /// `core.hooksPath`). A relative path is never the workspace's: git
    /// moves to the repository `-C`, `--git-dir`, `GIT_DIR` or an operand
    /// names (`git-upload-pack /tmp/x`, `git fetch /tmp/x`), or to the top
    /// folder of the work tree, and reads it from there.
    fn git_config_files(&mut self, unit: &Unit) {
        if let Some(file) = self.settings_from_variable("git", unit, unit.shell) {
            self.add(Rule::Unknown, GIT_CONFIG_FILE, Some(&file));
        }
    }

    /// The files `git -c include.path=…` (`includeIf.<condition>.path`, in any
    /// case, also given through the environment) reads config from: git reads
    /// a file outside the workspace as it reads its own config, which can
    /// run a command (`core.fsmonitor`, `core.pager`, an alias). A relative
    /// path is no place the line shows, as for the files of config the line
    /// points git at (see [`Self::git_config_files`]).
    fn git_config_includes(&mut self, unit: &Unit, configs: &[&str]) {
        let outside = configs.iter().any(|config| {
            let Some((key, file)) = config.split_once('=') else {
                return false;
            };
            let key = key.trim().to_ascii_lowercase();
            let includes = key == "include.path"
                || key
                    .strip_prefix("includeif.")
                    .is_some_and(|rest| rest.len() > PATH_KEY.len() && rest.ends_with(PATH_KEY));
            includes
                && !self.git_value_ours(
                    unit,
                    unit.shell,
                    "GIT_CONFIG_GLOBAL",
                    &Arg::Known(file.to_string()),
                )
        });
        if outside {
            self.add(Rule::Unknown, GIT_CONFIG_FILE, None);
        }
    }

    /// The repository git works in, which it reads config from and runs
    /// programs of (`core.fsmonitor`, hooks): where `-C` moves it to (each
    /// from the one before), and the places `--git-dir`, `--work-tree`,
    /// `GIT_DIR` and `GIT_WORK_TREE` name, a relative one from where `-C`
    /// moved. A repository in a workspace is the workspace's own, as a script
    /// there is; one outside it, or only known when it runs, is config the
    /// guard does not read. Where the line is, with none of these, is left
    /// alone.
    fn git_repository(&mut self, unit: &Unit, folders: &[&Arg], places: &[Arg]) {
        let shell = unit.shell;
        let empty = |arg: &Arg| matches!(arg, Arg::Known(text) if text.is_empty());
        let moves: Vec<&Arg> = folders.iter().copied().filter(|arg| !empty(arg)).collect();
        // Where git is after its `-C`s.
        let mut from: Option<Arg> = None;
        for folder in &moves {
            // A pattern is read from the folder it starts in, whatever it
            // picks below it.
            let folder = match folder {
                Arg::Known(text) => Arg::Known(pattern_folder(text)),
                other => (*other).clone(),
            };
            from = Some(within(
                from.as_ref().or(unit.dir.as_deref()),
                &folder,
                shell,
            ));
        }
        if let (Some(at), Some(last)) = (&from, moves.last()) {
            if !self.git_place_ours(unit, None, at) && !self.beside_workspace(unit, at) {
                self.add(Rule::Unknown, GIT_REPOSITORY, Some(last));
                return;
            }
        }
        let from = from.as_ref().or(unit.dir.as_deref());
        let (values, _) = unit
            .argument_variables
            .settings_values(unit::MOST_SETTINGS_VALUES);
        let variables = values
            .into_iter()
            .filter(|(name, _)| matches!(name.as_str(), "GIT_DIR" | "GIT_WORK_TREE"))
            .map(|(_, value)| value);
        let outside = places
            .iter()
            .chain(variables)
            .find(|place| !self.git_place_ours(unit, from, place));
        if let Some(place) = outside {
            self.add(Rule::Unknown, GIT_REPOSITORY, Some(place));
        }
    }

    /// Whether `folder`, where `-C` moves git to, is next to the workspace:
    /// a folder (or one below it) in the one that holds the workspace folder
    /// the line runs in (`git -C ../other status` from `/work/app`, for
    /// `/work/other`), the
    /// repositories an agent works on beside each other. It is the user's
    /// own, as the workspace is, and the folder that holds them all is not
    /// (`git -C .. status`), nor is a temporary folder, a home directory or a
    /// system folder, which the place of the folder says.
    fn beside_workspace(&self, unit: &Unit, folder: &Arg) -> bool {
        let shell = unit.shell;
        let dir = unit.dir.as_deref();
        let here = Arg::Known(".".to_string());
        let Some(Arg::Known(top)) = self.resolver.workspace_of(dir, &here, shell) else {
            return false;
        };
        let Some(text) = folder.known() else {
            return false;
        };
        let Some(found) = self.resolver.absolute(text, shell) else {
            return false;
        };
        // The folder that holds the workspace folder is no root, and the
        // folder is below it, not it.
        let Some(holder) = std::path::Path::new(&top)
            .parent()
            .filter(|holder| holder.parent().is_some())
        else {
            return false;
        };
        found
            .strip_prefix(holder)
            .is_ok_and(|rest| rest.components().next().is_some())
            && self
                .resolver
                .place_name(None, folder, shell, unit.hidden, Access::Item)
                == Place::Outside
    }

    /// Whether `place`, a repository or a work tree git is pointed at, read
    /// from `from`, is in a workspace, or names none.
    fn git_place_ours(&self, unit: &Unit, from: Option<&Arg>, place: &Arg) -> bool {
        match place {
            Arg::Known(text) if text.is_empty() => true,
            Arg::Known(_) => self
                .resolver
                .workspace_of(from, place, unit.shell)
                .is_some(),
            Arg::Null => true,
            other => self.is_working_folder(unit, unit.shell, other),
        }
    }

    /// The folder git runs its programs from (`GIT_EXEC_PATH`, `git
    /// --exec-path=…`; a bare `--exec-path` only prints it): `fetch` starts
    /// `git-remote-https` and `git-upload-pack` from there, and any command
    /// git does not have is the program of its name there. A folder in a
    /// workspace is the workspace's own; one outside, or only known when it
    /// runs, is code the guard does not read. None, written as an empty
    /// value, is git's own.
    fn git_exec_path(&mut self, unit: &Unit, options: &[Arg]) {
        let variables = unit
            .argument_variables
            .settings_values(unit::MOST_SETTINGS_VALUES)
            .0
            .into_iter()
            .filter(|(name, _)| name.as_str() == "GIT_EXEC_PATH")
            .map(|(_, value)| value)
            .filter(|value| !matches!(value, Arg::Null));
        let outside = options
            .iter()
            .chain(variables)
            .find(|value| !self.git_value_ours(unit, unit.shell, "GIT_EXEC_PATH", value));
        if let Some(value) = outside {
            self.add(Rule::Unknown, GIT_EXEC_PATH_OUTSIDE, Some(value));
        }
    }

    /// A config setting only known when it runs: `unknown`, unless what is
    /// written of it names a key whose value git never runs.
    fn unread_config(&mut self, value: &Arg, shell: Shell) {
        let setting = Unread {
            arg: value,
            prefix: "",
        };
        if !harmless_setting(&setting, shell) {
            self.add(
                Rule::Unknown,
                "gives git config only known when it runs",
                Some(value),
            );
        }
    }

    /// git's commands that throw work away. An argument only known when it
    /// runs that may be the option that makes one do so (`git push $F
    /// origin main`, `git push "-$F" origin main`, see [`may_be_option`])
    /// is taken as given, and the finding says it may (see [`hedged`]); an
    /// option that keeps work is taken only as written.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    fn git(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let Global {
            at,
            repository,
            folders,
            places,
            exec_paths,
            configs,
            unread: unread_settings,
        } = git_global(args);
        // The config the line gives git through its environment, as `-c`
        // gives it (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_KEY_0`).
        let environment = environment_config(unit);
        let given = configs.len();
        let configs: Vec<&str> = configs
            .into_iter()
            .chain(environment.configs.iter().map(String::as_str))
            .collect();
        // A `-c` config value that makes git run a command of its own: an
        // alias body starting `!`, or a program git calls (pager, editor,
        // ssh, hooks).
        if configs.iter().any(|config| config_executes(config)) {
            self.add(
                Rule::Unknown,
                "runs a command through git config",
                repository,
            );
        }
        self.git_config_files(unit);
        self.git_config_includes(unit, &configs);
        self.git_repository(unit, &folders, &places);
        self.git_exec_path(unit, &exec_paths);
        // A setting whose value is only known when it runs may be any of
        // those, unless what is written of it names a key whose value git
        // never runs.
        let unread_setting = unread_settings
            .iter()
            .find(|setting| !harmless_setting(setting, shell))
            .map(|setting| setting.arg)
            .or(environment.unread.as_ref());
        if let Some(setting) = unread_setting {
            self.add(
                Rule::Unknown,
                "gives git config only known when it runs",
                Some(setting),
            );
        }
        // A subcommand only known when it runs may be any of them, those
        // that throw work away among them (`git $CMD`: `clean -fdx`, `reset
        // --hard`, `push --force`). PowerShell's `"$null"` is an empty
        // string, which git refuses as a subcommand.
        let Some(sub) = args.get(at).filter(|arg| !matches!(arg, Arg::Null)) else {
            return;
        };
        let Some(sub) = sub.known() else {
            self.add(
                Rule::Unknown,
                "runs a git command only known when it runs",
                args.get(at),
            );
            return;
        };
        let rest = &args[at + 1..];
        // `git clone -c KEY=VALUE` (`--config`) sets config in the new
        // repository, which the clone itself already uses (its
        // `core.sshCommand`), as `git -c` does.
        if sub == "clone" {
            self.clone_config(rest, shell);
        }
        // Both copy a template folder, hooks included, into the repository
        // they make.
        if matches!(sub, "clone" | "init") {
            self.template_hooks(unit, (sub, repository), rest, configs.split_at(given));
        }
        let flag = |short: Option<char>, long: Option<&str>| git_flag(rest, short, long);
        // Whether an argument only known when it runs may be the option.
        let unread = |short: Option<char>, long: Option<&str>| {
            may_be_option(rest, shell, |start| could_be(start, short, long))
        };
        // `git branch` and `git tag` refuse a delete beside a listing (`-l`,
        // and `-v` for a tag), so with one written, an argument only known
        // when it runs is no delete.
        let lists = flag(Some('l'), Some("list"));
        // `-c clean.requireForce=false` lets `clean` delete without `-f`.
        let force_needless = configs.iter().any(|config| {
            config.split_once('=').is_some_and(|(key, value)| {
                key.eq_ignore_ascii_case("clean.requireforce")
                    && matches!(
                        value.to_ascii_lowercase().as_str(),
                        "false" | "0" | "no" | "off"
                    )
            })
        });
        let operands = operands(rest, &[]);
        let first = operands.first().and_then(|arg| arg.known());
        // What a push that rewrites or deletes says, with `maybe` as below:
        // a force says to lease instead, and a lease alone (`git push
        // --force-with-lease`), which rewrites a branch only when nobody
        // pushed to it since, says so. A lease beside anything that forces,
        // deletes or is only known when it runs is read as a plain force,
        // with no advice: the lease is already written, and leasing a
        // delete still deletes.
        let push = |maybe: bool| -> Said {
            let forces = flag(Some('f'), Some("force"))
                || (maybe && unread(Some('f'), Some("force")))
                || operands.iter().any(|arg| refspec_starts(arg, shell, '+'));
            // Written as the lease, not as `--force`, which git also takes
            // as a prefix of `--force-with-lease` but reads as itself.
            let lease = rest
                .iter()
                .filter_map(Arg::known)
                .take_while(|text| *text != "--")
                .any(|text| text.starts_with("--force-w"));
            let deletes = flag(None, Some("mirror"))
                || flag(Some('d'), Some("delete"))
                || flag(None, Some("prune"))
                || operands.iter().any(|arg| refspec_starts(arg, shell, ':'));
            let leased = lease
                && !unread(Some('f'), Some("force"))
                && !deletes
                && operands.iter().all(|arg| arg.known().is_some());
            if forces {
                if lease || deletes {
                    REWRITES.into()
                } else {
                    Said::instead(REWRITES, "use `git push --force-with-lease`")
                }
            } else if leased {
                "rewrites a branch on the remote unless someone pushed since".into()
            } else {
                REWRITES.into()
            }
        };
        // Whether git's own options move it to another repository, where a
        // dry run typed in this folder would list something else.
        let elsewhere = args[..at].iter().filter_map(Arg::known).any(|text| {
            text == "-C" || text.starts_with("--git-dir") || text.starts_with("--work-tree")
        });
        // What the line does with the options it shows, or, with `maybe`,
        // with an argument only known when it runs taken as an option that
        // throws work away.
        let judge = |maybe: bool| -> Option<(Rule, Said)> {
            let may = |short: Option<char>, long: Option<&str>| {
                flag(short, long) || (maybe && unread(short, long))
            };
            let deletes = |short: Option<char>, long: Option<&str>, listing: bool| {
                flag(short, long) || (maybe && !listing && unread(short, long))
            };
            Some(match sub {
                "reset" if may(None, Some("hard")) => (
                    Rule::GitDiscard,
                    Said::instead("throws away uncommitted changes", STASH_FIRST),
                ),
                "clean"
                    if (force_needless || may(Some('f'), Some("force"))) && !git_dry_run(rest) =>
                {
                    (
                        Rule::GitDiscard,
                        Said::instead(
                            "deletes untracked files",
                            match clean_dry_run(rest) {
                                Some(dry) if !elsewhere => {
                                    format!("list what would go first (`{dry}`)")
                                }
                                _ => CLEAN_SAME.to_string(),
                            },
                        ),
                    )
                }
                "checkout"
                    if may(Some('f'), Some("force"))
                        || rest
                            .iter()
                            .position(|arg| arg.known() == Some("--"))
                            .is_some_and(|dashes| dashes + 1 < rest.len())
                        || operands.iter().any(|arg| arg.known() == Some(".")) =>
                {
                    (Rule::GitDiscard, Said::instead(CHANGES, STASH_FIRST))
                }
                "restore"
                    if !flag(Some('S'), Some("staged")) || may(Some('W'), Some("worktree")) =>
                {
                    (Rule::GitDiscard, Said::instead(CHANGES, STASH_FIRST))
                }
                "switch" if may(None, Some("discard-changes")) || may(Some('f'), Some("force")) => {
                    (Rule::GitDiscard, Said::instead(CHANGES, STASH_FIRST))
                }
                "stash" if matches!(first, Some("drop" | "clear")) => {
                    (Rule::GitDiscard, "deletes stashed changes".into())
                }
                "branch"
                    if deletes(Some('D'), None, lists)
                        || (flag(Some('d'), Some("delete")) && flag(Some('f'), Some("force"))) =>
                {
                    (
                        Rule::GitDiscard,
                        Said::instead(
                            "deletes a branch even if it is not merged",
                            "use `git branch -d`, which keeps a branch that is not merged",
                        ),
                    )
                }
                "push"
                    if may(Some('f'), Some("force"))
                        || flag(None, Some("force-with-lease"))
                        || flag(None, Some("force-if-includes"))
                        || flag(None, Some("mirror"))
                        || flag(Some('d'), Some("delete"))
                        || flag(None, Some("prune"))
                        || operands.iter().any(|arg| forced_refspec(arg, shell)) =>
                {
                    (Rule::GitRemote, push(maybe))
                }
                "filter-branch" | "filter-repo" => {
                    (Rule::GitHistory, "rewrites the repository's history".into())
                }
                "reflog" if matches!(first, Some("expire" | "delete")) => (
                    Rule::GitHistory,
                    "removes what git keeps to undo mistakes".into(),
                ),
                "gc" if (maybe && unread(None, Some("prune")))
                    || rest.iter().filter_map(Arg::known).any(|text| {
                        text.split_once('=').is_some_and(|(name, value)| {
                            matches!(value, "now" | "all") && git_long(name, "prune")
                        })
                    }) =>
                {
                    (
                        Rule::GitHistory,
                        "removes what git keeps to undo mistakes".into(),
                    )
                }
                "config" => {
                    let (rule, reason) = config_set(rest, shell)?;
                    (rule, reason.into())
                }
                "update-ref" if may(Some('d'), None) => (Rule::GitDiscard, "deletes a ref".into()),
                // A tag has no reflog to bring it back from.
                "tag"
                    if deletes(
                        Some('d'),
                        Some("delete"),
                        lists || flag(Some('v'), Some("verify")),
                    ) =>
                {
                    (Rule::GitDiscard, "deletes a tag".into())
                }
                // A tag given again by force moves; where it pointed is gone.
                "tag"
                    if flag(Some('f'), Some("force"))
                        && !operands.is_empty()
                        && !flag(Some('l'), Some("list"))
                        && !flag(Some('v'), Some("verify")) =>
                {
                    (
                        Rule::GitDiscard,
                        "moves a tag, losing where it pointed".into(),
                    )
                }
                sub if is_submodule(sub)
                    && first == Some("update")
                    && may(Some('f'), Some("force")) =>
                {
                    (Rule::GitDiscard, "throws away changes in submodules".into())
                }
                sub if is_submodule(sub)
                    && first == Some("deinit")
                    && may(Some('f'), Some("force")) =>
                {
                    (Rule::GitDiscard, "throws away a submodule's changes".into())
                }
                "worktree" if first == Some("remove") && may(Some('f'), Some("force")) => (
                    Rule::GitDiscard,
                    "deletes a worktree with its changes".into(),
                ),
                _ => return None,
            })
        };
        if let Some((rule, said)) = judge(false) {
            self.add(rule, said, repository);
        } else if let Some((rule, said)) = judge(true) {
            let said = Said {
                reason: hedged(&said.reason),
                ..said
            };
            self.add(rule, said, repository);
        }
    }
}

impl Checker<'_> {
    /// git's commands that write files in the work tree from data the line
    /// does not show: `apply` the files a patch names, below the folder git
    /// runs in; `am`, `cherry-pick`, `revert`, `stash apply` and `pop`,
    /// `read-tree -u` and `checkout-index` the files a patch, a commit or
    /// the index holds, anywhere in the work tree, and so does a branch move
    /// (see [`moves_branch`]); `checkout` and `restore` given paths the
    /// files a revision holds below them. Each may change a
    /// protected path the folder holds (see [`Checker::changes_in`]). The
    /// folder git runs in is `-C`'s, or the one the line is in; the top of
    /// the work tree is the workspace folder that holds it, and is only
    /// known when it runs outside every workspace folder.
    fn git_work_tree(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let Global { at, repository, .. } = git_global(args);
        let Some(sub) = args.get(at).and_then(Arg::known) else {
            return;
        };
        let rest = &args[at + 1..];
        let flag = |short: Option<char>, long: Option<&str>| git_flag(rest, short, long);
        // `--work-tree` moves the work tree where the line may not show.
        let moved = args[..at]
            .iter()
            .any(|arg| arg.text().starts_with("--work-tree"));
        let scope = unit.scope();
        let unknown = || Arg::Unknown("the work tree git is given".to_string());
        let (folder, top) = if moved {
            (unknown(), unknown())
        } else {
            let folder = repository
                .cloned()
                .unwrap_or_else(|| Arg::Known(".".to_string()));
            let top = self
                .resolver
                .workspace_of(scope.dir, &folder, shell)
                .unwrap_or_else(unknown);
            (folder, top)
        };
        let anywhere = match sub {
            "am" => !flag(None, Some("quit")) && !flag(None, Some("show-current-patch")),
            "cherry-pick" | "revert" => !flag(None, Some("quit")),
            "stash" => matches!(rest.first().and_then(Arg::known), Some("apply" | "pop")),
            "read-tree" => flag(Some('u'), None),
            "checkout-index" => !flag(None, Some("temp")),
            _ => false,
        };
        // A branch move writes what the commit it moves to holds, anywhere
        // in the work tree; it is not a write to the folder git runs in.
        let before = self.found.len();
        if moves_branch(sub, rest) {
            self.changes_in(shell, scope, &top);
        }
        // What the move may change holds what its paths may.
        let moved_found = self.found.len() > before;
        if anywhere {
            let before = self.found.len();
            self.write_folder(shell, scope, &folder, "patches files in");
            if self.found.len() == before {
                self.changes_in(shell, scope, &top);
            }
            return;
        }
        match sub {
            // `--check`, `--stat`, `--numstat` and `--summary` only report,
            // unless `--apply` turns the patching back on.
            "apply"
                if !flag(None, Some("cached"))
                    && (flag(None, Some("apply"))
                        || !(flag(None, Some("check"))
                            || flag(None, Some("stat"))
                            || flag(None, Some("numstat"))
                            || flag(None, Some("summary")))) =>
            {
                self.write_folder(shell, scope, &folder, "patches files in");
            }
            "checkout" | "restore" => {
                if sub == "restore"
                    && flag(Some('S'), Some("staged"))
                    && !flag(Some('W'), Some("worktree"))
                {
                    return;
                }
                // Paths read from a file or the input may be any in the
                // work tree, `:/` among them.
                if flag(None, Some("pathspec-from-file")) {
                    self.changes_in(shell, scope, &top);
                    return;
                }
                if moved_found {
                    return;
                }
                for (path, from_top) in pathspecs(sub, rest) {
                    let path = within(Some(if from_top { &top } else { &folder }), &path, shell);
                    self.changes_in(shell, scope, &path);
                }
            }
            _ => {}
        }
    }
}

/// Whether a git subcommand moves the work tree to another commit or
/// branch, rewriting what it holds from history the line does not show:
/// `pull` but a dry run, `merge` and `rebase` but those options that only
/// end or show one in progress (`--abort` moves back), `switch` given a
/// branch or a start point, or `--orphan`, which empties the work tree,
/// `checkout` given one operand that may name a revision and no paths after
/// `--`, `reset --merge`, and `reset --keep` given a commit, and `bisect`
/// but the subcommands that only show (`log`, `view`, `visualize`, `terms`,
/// `help`) and a `start` that checks nothing out (`--no-checkout`, or no
/// revision). A word only known when it runs may be one or none, or several,
/// so a `checkout` with one is read as a move. Only an option as written
/// stops a move; `-h` and `--help` stop every one, since git then only
/// shows how to use it.
fn moves_branch(sub: &str, rest: &[Arg]) -> bool {
    let flag = |long: &str| git_flag(rest, None, Some(long));
    let help = rest
        .iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .any(|text| text == "-h" || text == "--help");
    if help {
        return false;
    }
    match sub {
        "pull" => !flag("dry-run"),
        "merge" => !(flag("quit") || flag("continue")),
        "rebase" => !(flag("quit") || flag("edit-todo") || flag("show-current-patch")),
        "reset" => flag("merge") || (flag("keep") && !operands(rest, &[]).is_empty()),
        "bisect" => {
            const TERMS: [&str; 4] = ["--term-old", "--term-new", "--term-bad", "--term-good"];
            let dashes = rest
                .iter()
                .position(|arg| arg.known() == Some("--"))
                .unwrap_or(rest.len());
            let words = operands(&rest[..dashes], &TERMS);
            match words.split_first() {
                None => false,
                Some((first, revisions)) => match first.known() {
                    Some("log" | "view" | "visualize" | "terms" | "help") => false,
                    Some("start") => !flag("no-checkout") && !revisions.is_empty(),
                    _ => true,
                },
            }
        }
        "switch" => {
            flag("orphan")
                || !operands(
                    rest,
                    &[
                        "-c",
                        "-C",
                        "--create",
                        "--force-create",
                        "--orphan",
                        "--conflict",
                    ],
                )
                .is_empty()
        }
        "checkout" => {
            let dashes = rest.iter().position(|arg| arg.known() == Some("--"));
            let (before, after) = match dashes {
                Some(at) => (&rest[..at], &rest[at + 1..]),
                None => (rest, &[][..]),
            };
            if !after.is_empty() || flag("pathspec-from-file") {
                return false;
            }
            let named = operands(
                before,
                &["-b", "-B", "--orphan", "--conflict", "--pathspec-from-file"],
            );
            named.iter().any(|arg| arg.known().is_none())
                || matches!(named.as_slice(), [only] if only.known().is_some_and(may_be_revision))
        }
        _ => false,
    }
}

/// Whether `git checkout` may read an operand as a revision: a name git
/// refuses as a ref, and that no revision expression is either (`.`, `..`,
/// `./src`, `src/`, a wildcard, a Windows path), is a path. A commit found
/// by its message (`HEAD^{/fix*}`, `:/fix`) or a reflog entry (`main@{1}`)
/// may hold any of those, and is a revision.
fn may_be_revision(text: &str) -> bool {
    if text.contains("^{") || text.contains("@{") || text.starts_with(":/") {
        return true;
    }
    !(text.ends_with('/')
        || text.contains(['*', '?', '[', '\\'])
        || text.split('/').any(|part| part.starts_with('.')))
}

/// The paths `git checkout` or `git restore` is given, each as the folder
/// it reaches below and whether it starts at the top of the work tree:
/// what follows `--`, or every operand (a revision among them is a name
/// that holds nothing). A pathspec with a wildcard matches at any depth
/// below the folder it starts in, since git's `*` matches `/` too; magic is
/// read as the whole folder, the top of the work tree for `:/` and
/// `:(top)`.
fn pathspecs(sub: &str, rest: &[Arg]) -> Vec<(Arg, bool)> {
    let valued: &[&str] = if sub == "checkout" {
        &["-b", "-B", "--orphan", "--conflict", "--pathspec-from-file"]
    } else {
        &["-s", "--source", "--conflict", "--pathspec-from-file"]
    };
    let dashes = rest.iter().position(|arg| arg.known() == Some("--"));
    let paths: Vec<&Arg> = match dashes {
        Some(at) => rest[at + 1..].iter().collect(),
        None => operands(rest, valued),
    };
    let whole = || Arg::Known(".".to_string());
    paths
        .into_iter()
        .map(|path| match path.known() {
            Some(text) if text.starts_with(":/") || top_magic(text) => (whole(), true),
            Some(text) if text.starts_with(':') => (whole(), false),
            Some(text) if glob::has_wildcard(text) => (Arg::Known(pattern_folder(text)), false),
            _ => (path.clone(), false),
        })
        .collect()
}

/// Whether a pathspec's long magic names `top` (`:(top)x`, `:(glob,top)x`).
fn top_magic(text: &str) -> bool {
    text.strip_prefix(":(")
        .and_then(|magic| magic.split_once(')'))
        .is_some_and(|(magic, _)| {
            magic
                .split(',')
                .any(|word| word.trim().eq_ignore_ascii_case("top"))
        })
}

/// What a push that rewrites or deletes says, when nothing better is known.
const REWRITES: &str = "rewrites or deletes branches on the remote";

/// What to do instead of a `git clean` that deletes, when the dry run
/// cannot be spelled out from the line: it moves git to another repository,
/// or an argument that may be an option is only known when it runs.
const CLEAN_SAME: &str = "list what would go first with `git clean -n` and the same options";

/// What to do instead of throwing changes away.
const STASH_FIRST: &str = "stash the changes first (`git stash`)";

/// What a checkout, restore or switch that throws changes away says.
const CHANGES: &str = "throws away changes to files";

/// Whether a `git push` operand is a refspec that forces (`+main`) or
/// deletes (`:main`) a branch on the remote (see [`refspec_starts`]).
fn forced_refspec(arg: &Arg, shell: Shell) -> bool {
    refspec_starts(arg, shell, '+') || refspec_starts(arg, shell, ':')
}

/// Whether a `git push` operand starts with `start`: written so, or only
/// known when it runs and starting so (`"+$B"`), whatever the rest holds.
fn refspec_starts(arg: &Arg, shell: Shell, start: char) -> bool {
    match arg.known() {
        Some(text) => text.starts_with(start),
        None => unknown_start(arg, shell).is_some_and(|text| text.starts_with(start)),
    }
}

/// The dry run of a `git clean` that deletes: `git clean -n`, with the `-d`,
/// `-x` and `-X` it is given, so it lists what the same clean would delete
/// in its folders and among the ignored files. Its options are read as
/// [`git_dry_run`] reads them: the value of `-e`/`--exclude` is a pattern.
/// `None` when an argument before `--` is only known when it runs, since it
/// may hold a `-d` or `-x` the dry run would then leave out.
fn clean_dry_run(args: &[Arg]) -> Option<String> {
    let mut options = String::from("n");
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let text = arg.known()?;
        if text == "--" {
            break;
        }
        if text.starts_with("--") {
            if !text.contains('=') && git_long(text, "exclude") {
                words.next();
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            if !bundle.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let (flags, pattern) = bundle.split_once('e').unwrap_or((bundle, ""));
            for short in flags.chars().filter(|c| matches!(c, 'd' | 'x' | 'X')) {
                if !options.contains(short) {
                    options.push(short);
                }
            }
            if bundle.contains('e') && pattern.is_empty() {
                words.next();
            }
        }
    }
    Some(format!("git clean -{options}"))
}

/// A library awk loads with `-i`, `--include` or `@include`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Library<'a> {
    /// gawk's `inplace`, which edits each file awk reads.
    InPlace,
    /// Any other, which the guard does not read.
    Other,
    /// One only known when it runs, which may be either.
    Unread(&'a Arg),
}

/// The library an `-i` value names.
fn library(value: Value<'_>) -> Library<'_> {
    match value {
        Value::Joined(name) => named_library(name),
        Value::Word(arg) => match arg.known() {
            Some(name) => named_library(name),
            None => Library::Unread(arg),
        },
    }
}

/// How a gawk option takes a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    Nothing,
    /// The rest of the word, or else the next word.
    Value,
    /// Only the rest of the word (`-oFILE`, `--profile=FILE`).
    Optional,
}

/// gawk's options as its `getopt_long` table has them: the long name, the
/// letter (none for a space), and how it takes a value.
const AWK_OPTIONS: [(&str, char, Takes); 33] = [
    ("assign", 'v', Takes::Value),
    ("bignum", 'M', Takes::Nothing),
    ("characters-as-bytes", 'b', Takes::Nothing),
    ("copyright", 'C', Takes::Nothing),
    ("csv", 'k', Takes::Nothing),
    ("debug", 'D', Takes::Optional),
    ("dump-variables", 'd', Takes::Optional),
    ("exec", 'E', Takes::Value),
    ("field-separator", 'F', Takes::Value),
    ("file", 'f', Takes::Value),
    ("gen-pot", 'g', Takes::Nothing),
    ("help", 'h', Takes::Nothing),
    ("include", 'i', Takes::Value),
    ("lint", 'L', Takes::Optional),
    ("lint-old", 't', Takes::Nothing),
    ("load", 'l', Takes::Value),
    ("locale", 'Z', Takes::Value),
    ("no-optimize", 's', Takes::Nothing),
    ("non-decimal-data", 'n', Takes::Nothing),
    ("nostalgia", ' ', Takes::Nothing),
    ("optimize", 'O', Takes::Nothing),
    ("parsedebug", 'Y', Takes::Nothing),
    ("persist", ' ', Takes::Optional),
    ("posix", 'P', Takes::Nothing),
    ("pretty-print", 'o', Takes::Optional),
    ("profile", 'p', Takes::Optional),
    ("re-interval", 'r', Takes::Nothing),
    ("sandbox", 'S', Takes::Nothing),
    ("source", 'e', Takes::Value),
    ("trace", 'I', Takes::Nothing),
    ("traditional", 'c', Takes::Nothing),
    ("use-lc-numeric", 'N', Takes::Nothing),
    ("version", 'V', Takes::Nothing),
];

/// An option's value: the rest of its word, or the next word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value<'a> {
    Joined(&'a str),
    Word(&'a Arg),
}

impl<'a> Value<'a> {
    fn known(self) -> Option<&'a str> {
        match self {
            Self::Joined(text) => Some(text),
            Self::Word(arg) => arg.known(),
        }
    }

    fn arg(self) -> Arg {
        match self {
            Self::Joined(text) => Arg::Known(text.to_string()),
            Self::Word(arg) => arg.clone(),
        }
    }
}

/// What gawk's options say.
#[derive(Default)]
struct AwkOptions<'a> {
    /// Each option given, by its long name, with its value.
    options: Vec<(&'static str, Option<Value<'a>>)>,
    /// The first word that is an option the guard cannot tell: a long one
    /// more than one name starts with, or a `-W` one only known when it
    /// runs.
    unread: Option<&'a Arg>,
    /// Where the operands start: past the options, `--` and `-E`'s file.
    end: usize,
}

/// gawk's options, read as its `getopt_long` reads them up to the first word
/// that is not one (its option list starts with `+`): a bundle one letter
/// at a time (`-bf s.awk`), a letter that takes a value taking the rest of
/// the bundle or else the next word, and one that may take one only the
/// rest; a long option by any prefix only one name starts with
/// (`--incl=inplace`), its value after `=` or in the next word; `-W name`
/// as `--name`. `-E` is the last option gawk reads.
fn awk_options(args: &[Arg]) -> AwkOptions<'_> {
    let mut read = AwkOptions::default();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            break;
        };
        if text == "--" {
            at += 1;
            break;
        }
        let Some(option) = text.strip_prefix('-').filter(|option| !option.is_empty()) else {
            break;
        };
        at += 1;
        if let Some(long) = option.strip_prefix('-') {
            awk_long(long, arg, args, &mut at, &mut read);
        } else {
            awk_bundle(option, arg, args, &mut at, &mut read);
        }
        if read.options.last().is_some_and(|(name, _)| *name == "exec") {
            break;
        }
    }
    read.end = at.min(args.len());
    read
}

/// The letters of the bundle `bundle` (past its dash), from the word `arg`;
/// a value in the next word is the one at `at`.
fn awk_bundle<'a>(
    bundle: &'a str,
    arg: &'a Arg,
    args: &'a [Arg],
    at: &mut usize,
    read: &mut AwkOptions<'a>,
) {
    for (index, letter) in bundle.char_indices() {
        let rest = &bundle[index + letter.len_utf8()..];
        if letter == 'W' {
            if rest.is_empty() {
                let word = args.get(*at);
                *at += 1;
                match word.map(|word| (word, word.known())) {
                    Some((word, None)) => read.unread = read.unread.or(Some(word)),
                    Some((_, Some(long))) => awk_long(long, arg, args, at, read),
                    None => {}
                }
            } else {
                awk_long(rest, arg, args, at, read);
            }
            return;
        }
        let Some(&(name, _, takes)) = AWK_OPTIONS
            .iter()
            .find(|(_, short, _)| *short == letter && letter != ' ')
        else {
            continue;
        };
        let value = match takes {
            Takes::Nothing => {
                read.options.push((name, None));
                continue;
            }
            Takes::Optional => (!rest.is_empty()).then_some(Value::Joined(rest)),
            Takes::Value if rest.is_empty() => {
                *at += 1;
                args.get(*at - 1).map(Value::Word)
            }
            Takes::Value => Some(Value::Joined(rest)),
        };
        read.options.push((name, value));
        return;
    }
}

/// The long option `text` names (`name` or `name=value`, past its dashes),
/// from the word `arg`; a value in the next word is the one at `at`.
fn awk_long<'a>(
    text: &'a str,
    arg: &'a Arg,
    args: &'a [Arg],
    at: &mut usize,
    read: &mut AwkOptions<'a>,
) {
    let (name, joined) = match text.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (text, None),
    };
    if name.is_empty() {
        return;
    }
    let prefixed: Vec<_> = AWK_OPTIONS
        .iter()
        .filter(|(full, _, _)| full.starts_with(name))
        .collect();
    let found =
        AWK_OPTIONS
            .iter()
            .find(|(full, _, _)| *full == name)
            .or(match prefixed.as_slice() {
                [only] => Some(*only),
                _ => None,
            });
    let Some(&(full, _, takes)) = found else {
        // A prefix more than one name starts with: gawk stops there, and
        // the guard cannot tell which it would have been.
        if prefixed.len() > 1 {
            read.unread = read.unread.or(Some(arg));
        }
        return;
    };
    let value = match (takes, joined) {
        (Takes::Nothing, _) | (Takes::Optional, None) => None,
        (_, Some(value)) => Some(Value::Joined(value)),
        (Takes::Value, None) => {
            *at += 1;
            args.get(*at - 1).map(Value::Word)
        }
    };
    read.options.push((full, value));
}

/// The library `name` is: gawk finds `inplace` as `inplace.awk` in its own
/// folder.
fn named_library(name: &str) -> Library<'static> {
    if matches!(name, "inplace" | "inplace.awk") {
        Library::InPlace
    } else {
        Library::Other
    }
}

/// A directive in awk code: `@include "name"` or `@load "name"`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Directive {
    /// A library `@include` loads.
    Include(Library<'static>),
    /// A shared library `@load` loads.
    Load,
}

/// The directives in awk code, read as gawk's lexer reads them: `@` is a
/// token of its own, and the word after it, past spaces, tabs, carriage
/// returns and backslash-newlines, is a directive when it is `include` or
/// `load`. Only a word made of ASCII letters, digits and `_` is a name, so
/// `@loader` is no directive. An `@include` whose name is not a plain
/// string is a library the guard does not read. A directive is found in a
/// string or regex too, where gawk reads none: risky, not safe.
fn directives(code: &str) -> Vec<Directive> {
    code.split('@')
        .skip(1)
        .filter_map(|after| {
            let after = skip_blanks(after);
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            let (word, rest) = after.split_at(end);
            match word {
                "load" => Some(Directive::Load),
                "include" => Some(Directive::Include(
                    skip_blanks(rest)
                        .strip_prefix('"')
                        .and_then(|name| name.split_once('"'))
                        .map_or(Library::Other, |(name, _)| named_library(name)),
                )),
                _ => None,
            }
        })
        .collect()
}

/// awk code past the blanks gawk's lexer skips between two tokens: spaces,
/// tabs, carriage returns, and a backslash before a newline, with or
/// without a carriage return between.
fn skip_blanks(mut code: &str) -> &str {
    loop {
        let trimmed = code.trim_start_matches([' ', '\t', '\r']);
        match trimmed
            .strip_prefix("\\\n")
            .or_else(|| trimmed.strip_prefix("\\\r\n"))
        {
            Some(rest) => code = rest,
            None => return trimmed,
        }
    }
}

/// Whether `repo`, a repository a tool clones, is on another machine: a URL
/// (`https://…`, `ssh://…`, `git://…`) or git's `user@host:path` form.
fn remote_repository(repo: &str) -> bool {
    repo.contains("://")
        || repo
            .split_once(':')
            .is_some_and(|(host, _)| host.contains('@') && !host.contains(['/', '\\']))
}

/// The functions of rundll32 known to run nothing but themselves: locking
/// the workstation. Any other is native code the guard does not read.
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

/// Whether `fc` is given `-l`, which lists the history and runs nothing (in
/// a bundle too, `-ln`), before any operand.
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

/// Whether an awk operand is an assignment (`x=1`, `ns::x=1`), which awk
/// reads as one and not as a file.
fn assigns(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
    })
}

/// Whether awk code runs a command or writes a file: `system`, a single
/// `|` (`"cmd" | getline`, `print | "sh"`; `||` is a logical or), or `>`
/// into a quoted file other than `/dev/stdout` or `/dev/stderr`.
fn awk_runs_commands(code: &str) -> bool {
    if code.contains("system") {
        return true;
    }
    let bytes = code.as_bytes();
    bytes.iter().enumerate().any(|(at, &byte)| {
        let before = at
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .copied();
        let after = bytes.get(at + 1).copied();
        match byte {
            b'|' => before != Some(b'|') && after != Some(b'|'),
            b'>' if before != Some(b'>') && after != Some(b'=') => code[at + 1..]
                .trim_start_matches('>')
                .trim_start()
                .strip_prefix('"')
                .is_some_and(|target| !target.starts_with("/dev/std")),
            _ => false,
        }
    })
}

/// Whether a git config `key=value` makes git run a command: an alias body
/// starting `!`, or a key whose value git executes.
fn config_executes(config: &str) -> bool {
    let Some((key, value)) = config.split_once('=') else {
        return false;
    };
    let key = key.trim().to_ascii_lowercase();
    if let Some(alias) = key.strip_prefix("alias.") {
        return !alias.is_empty() && value.trim_start().starts_with('!');
    }
    EXEC_CONFIG_KEYS.contains(&key.as_str())
}

/// What a `git config KEY VALUE` (or `git config set KEY VALUE`, git 2.46)
/// is when it sets a key whose value git runs: an alias that runs a command,
/// or a program git calls. The other subcommands, the options that read,
/// and a key alone only read. An argument only known when it runs keeps its
/// place: a key so is any key, and a value so is judged by its key, as the
/// known form is for a key git runs the value of, and as `-c` is for any
/// other (see [`harmless_key`]). An option only known when it runs may be
/// one that reads, and is read as none.
fn config_set(rest: &[Arg], shell: Shell) -> Option<(Rule, &'static str)> {
    let reads = rest.iter().filter_map(Arg::known).any(|text| {
        matches!(
            text,
            "--get"
                | "--get-all"
                | "--get-regexp"
                | "--get-urlmatch"
                | "--list"
                | "-l"
                | "--unset"
                | "--unset-all"
                | "--remove-section"
                | "--rename-section"
                | "--edit"
                | "-e"
        )
    });
    if reads {
        return None;
    }
    let operands = operands(rest, &["--file", "-f", "--blob", "--type", "--default"]);
    let mut words = operands.into_iter();
    let first = words.next()?;
    let (key, value) = match first.known() {
        Some("set") => (words.next()?, words.next()),
        Some("get" | "unset" | "list" | "edit" | "rename-section" | "remove-section") => {
            return None;
        }
        _ => (first, words.next()),
    };
    const UNREAD: (Rule, &str) = (Rule::Unknown, "sets git config only known when it runs");
    const ALIAS: (Rule, &str) = (Rule::Unknown, "sets a git alias that runs a command");
    const PROGRAM: (Rule, &str) = (Rule::SystemSettings, "sets git config that runs a program");
    let Some(written) = key.known() else {
        // A key alone is read, unless it splits into a key and a value.
        return (value.is_some() || may_split(key, shell)).then_some(UNREAD);
    };
    let value = value?;
    let lower = written.trim().to_ascii_lowercase();
    let alias = lower
        .strip_prefix("alias.")
        .is_some_and(|name| !name.is_empty());
    if let Some(text) = value.known() {
        return config_executes(&format!("{written}={text}")).then_some(if alias {
            ALIAS
        } else {
            PROGRAM
        });
    }
    if alias {
        // A body sure to start with something other than `!` is a git
        // command.
        let start = (!may_split(value, shell))
            .then(|| unknown_start(value, shell))
            .flatten();
        let git_command = start.is_some_and(|start| {
            let start = start.trim_start();
            !start.is_empty() && !start.starts_with('!')
        });
        return (!git_command).then_some(ALIAS);
    }
    if EXEC_CONFIG_KEYS.contains(&lower.as_str()) {
        return Some(PROGRAM);
    }
    (may_split(value, shell) || !harmless_key(&lower)).then_some(UNREAD)
}

/// The config the line gives git through the variables it reads as its own
/// `-c` (see [`crate::unit::git_config_variable`]), each variable read as
/// every value the line may have given it where git runs.
struct Environment {
    /// The `key=value` settings, as `-c` takes them: one for each value a
    /// variable may hold, the alternatives of a branch among them.
    configs: Vec<String>,
    /// A value only known when it runs, or one the guard does not read,
    /// that may set any key: `GIT_CONFIG_PARAMETERS`, a `GIT_CONFIG_COUNT`
    /// or `GIT_CONFIG_KEY_<n>`, a `GIT_CONFIG_VALUE_<n>` of a key that is
    /// not sure to be harmless, the variable itself for a pair the line
    /// does not set, or the line's more values than are read one by one
    /// ([`MOST_PAIRS`]).
    unread: Option<Arg>,
}

/// The most `GIT_CONFIG_KEY_<n>` pairs read, and the most values of one
/// variable read; a count above it, or more of either, may set any key.
const MOST_PAIRS: usize = 64;

/// The values the line may have given one of the variables git takes config
/// from, the newest first, back to the newest the line surely gives.
#[derive(Default)]
struct Held<'a> {
    values: Vec<&'a Arg>,
    /// Whether one of them is sure, so no older value is read.
    sure: bool,
    /// Whether there are more than [`MOST_PAIRS`] to read.
    past: bool,
}

/// Read what the line sets of the variables git takes config from, for the
/// git `unit` runs: `GIT_CONFIG_PARAMETERS` as git writes it for `-c`, and
/// the `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>` pairs below
/// `GIT_CONFIG_COUNT`, or every pair the line sets when it sets no count,
/// which may then be in the environment. Each variable holds any value the
/// line may have given it, as `GIT_SSH_COMMAND` does (a value in a branch, a
/// subshell, after `||` or a command's own does not hide the one before
/// it): every count it may hold, and for each pair every key with every
/// value, at most [`MOST_PAIRS`] pairs. A pair whose key the line does not
/// give may be any key the environment holds.
fn environment_config(unit: &Unit) -> Environment {
    let mut found = Environment {
        configs: Vec::new(),
        unread: None,
    };
    // One walk of the line's values, as every variable is read from it.
    let mut held: BTreeMap<&str, Held<'_>> = BTreeMap::new();
    for (name, value, sure) in unit.argument_variables.git_config_newest_sure_first() {
        let held = held.entry(name.as_str()).or_default();
        if held.sure || held.past {
            continue;
        }
        if held.values.len() == MOST_PAIRS {
            held.past = true;
            continue;
        }
        if !held.values.contains(&value) {
            held.values.push(value);
        }
        held.sure = sure;
    }
    let unread = |found: &mut Environment, arg: &Arg| {
        if found.unread.is_none() {
            found.unread = Some(arg.clone());
        }
    };
    let past = held.iter().find(|(_, held)| held.past);
    if let Some((name, _)) = past {
        unread(&mut found, &Arg::Unknown((*name).to_string()));
    }
    let values = |name: &str| held.get(name).map(|held| held.values.as_slice());
    for value in values(GIT_CONFIG_PARAMETERS).unwrap_or_default() {
        match value.known().and_then(parameters) {
            Some(configs) => found.configs.extend(configs),
            None => unread(&mut found, value),
        }
    }
    let mut indices: Vec<usize> = Vec::new();
    if let Some(counts) = values(GIT_CONFIG_COUNT) {
        let mut most = 0;
        for count in counts {
            match count.known().and_then(pair_count) {
                Some(count) if count <= MOST_PAIRS => most = most.max(count),
                _ => unread(&mut found, count),
            }
        }
        indices.extend(0..most);
    } else {
        indices = held
            .keys()
            .filter_map(|name| {
                name.strip_prefix("GIT_CONFIG_KEY_")
                    .or_else(|| name.strip_prefix("GIT_CONFIG_VALUE_"))
            })
            .filter_map(|index| index.parse().ok())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.len() > MOST_PAIRS {
            let named = Arg::Unknown(GIT_CONFIG_COUNT.to_string());
            unread(&mut found, &named);
            indices.clear();
        }
    }
    // Each key may go with each value; none the line gives is the key or
    // value the environment holds.
    let alternatives = |name: &str| -> Vec<Option<&Arg>> {
        values(name).map_or_else(
            || vec![None],
            |values| values.iter().map(|&v| Some(v)).collect(),
        )
    };
    let mut pairs = 0;
    'indices: for index in indices {
        let key_name = format!("GIT_CONFIG_KEY_{index}");
        let value_name = format!("GIT_CONFIG_VALUE_{index}");
        let (keys, values) = (alternatives(&key_name), alternatives(&value_name));
        for &key in &keys {
            for &value in &values {
                if pairs == MOST_PAIRS {
                    let named = Arg::Unknown(GIT_CONFIG_COUNT.to_string());
                    unread(&mut found, &named);
                    break 'indices;
                }
                pairs += 1;
                let Some(written) = key.and_then(Arg::known) else {
                    let named = Arg::Unknown(key_name.clone());
                    unread(&mut found, key.or(value).unwrap_or(&named));
                    continue;
                };
                match value.and_then(Arg::known) {
                    Some(text) => found.configs.push(format!("{written}={text}")),
                    None if harmless_key(&written.trim().to_ascii_lowercase()) => {}
                    None => {
                        let named = Arg::Unknown(value_name.clone());
                        unread(&mut found, value.unwrap_or(&named));
                    }
                }
            }
        }
    }
    found
}

/// What the line gives `GIT_TEMPLATE_DIR` where git runs.
struct TemplateVariable<'a> {
    /// Each value the line may have given it, the newest first, back to the
    /// newest the line surely gives (a value in a branch, a subshell, after
    /// `||`, or a command's own, does not hide the one before it).
    values: Vec<&'a Arg>,
    /// Whether no value is sure, so the variable may be unset.
    unset: bool,
    /// Whether there are more values than are read one by one: any may be it.
    past: bool,
}

/// The values `GIT_TEMPLATE_DIR` may hold for the `git clone` or `git init`
/// of `unit`, as `GIT_SSH_COMMAND`'s are read: every one the line may have
/// given, and one that surely follows hides those before it. At most
/// [`MOST_PAIRS`] are read.
fn template_variable(unit: &Unit) -> TemplateVariable<'_> {
    let mut found = TemplateVariable {
        values: Vec::new(),
        unset: true,
        past: false,
    };
    for (_, value, sure) in unit
        .argument_variables
        .newest_sure_first()
        .filter(|(name, _, _)| *name == GIT_TEMPLATE_DIR)
    {
        if found.values.len() == MOST_PAIRS {
            found.past = true;
            break;
        }
        if !found.values.contains(&value) {
            found.values.push(value);
        }
        if sure {
            found.unset = false;
            break;
        }
    }
    found
}

/// The value of the last `--template` (any prefix of it, `--templ=`) a `git
/// clone` or `git init` is given, with the word that gives it: joined with
/// `=`, or the word after. An empty value is no template.
fn template_option(args: &[Arg]) -> Option<(Arg, Option<&Arg>)> {
    let mut found = None;
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let Some(text) = arg.known() else {
            // `--template=$DIR`: the value is only known when it runs.
            if let Some(value) = unit::unknown_joined(arg, |name| git_long(name, "template")) {
                found = Some((value, Some(arg)));
            }
            continue;
        };
        if text == "--" {
            break;
        }
        if !git_long(text, "template") {
            continue;
        }
        match text.split_once('=') {
            Some((_, value)) => found = Some((Arg::Known(value.to_string()), Some(arg))),
            None => {
                if let Some(value) = words.next() {
                    found = Some((value.clone(), Some(value)));
                }
            }
        }
    }
    found
}

/// The value of an `init.templateDir` setting, as `-c` takes it
/// (`key=value`, the key in any case).
fn template_config(config: &str) -> Option<&str> {
    let (key, value) = config.split_once('=')?;
    key.trim()
        .eq_ignore_ascii_case("init.templatedir")
        .then_some(value)
}

/// How many pairs `GIT_CONFIG_COUNT` says git reads: a number in decimal,
/// and none for an empty value. `None` for one git refuses.
fn pair_count(text: &str) -> Option<usize> {
    if text.is_empty() {
        return Some(0);
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The settings `GIT_CONFIG_PARAMETERS` holds, as git writes them: each a
/// single-quoted `'key=value'`, or `'key'='value'`, set apart by spaces, a
/// quote inside written `'\''` (and `!` as `'\!'`). `None` for text git
/// would not read so, which the guard does not read either.
fn parameters(text: &str) -> Option<Vec<String>> {
    let mut configs = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if rest.is_empty() {
            return Some(configs);
        }
        let (key, after) = quoted(rest)?;
        rest = after;
        match rest.strip_prefix('=') {
            Some(after) => {
                let (value, after) = quoted(after)?;
                configs.push(format!("{key}={value}"));
                rest = after;
            }
            None => configs.push(key),
        }
        if !rest.is_empty() && !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            return None;
        }
    }
}

/// One single-quoted word at the start of `text`, as git's `sq_dequote`
/// reads it, and what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('\'')?;
    let mut word = String::new();
    loop {
        let end = rest.find('\'')?;
        word.push_str(&rest[..end]);
        rest = &rest[end + 1..];
        match rest.as_bytes() {
            [b'\\', quote @ (b'\'' | b'!'), b'\'', ..] => {
                word.push(char::from(*quote));
                rest = &rest[3..];
            }
            _ => return Some((word, rest)),
        }
    }
}

/// Whether a setting whose value is only known when it runs is sure to set
/// a key whose value git never runs, reads a file from or takes a command
/// from (see [`harmless_key`]): the key is written out in full before the
/// `=`, as in `-c "user.name=$NAME"` or `--config-env user.email=EMAIL`,
/// and the word stays one word when it runs: one that splits (`-c
/// user.name=$NAME`, cmd's `%NAME%`) may hand git more of its own options
/// (`-c alias.st=!cmd`), or another subcommand.
fn harmless_setting(setting: &Unread<'_>, shell: Shell) -> bool {
    if may_split(setting.arg, shell) {
        return false;
    }
    let start = match setting.arg.known() {
        Some(text) => Some(text.to_string()),
        None => unknown_start(setting.arg, shell),
    };
    start
        .as_deref()
        .and_then(|start| start.strip_prefix(setting.prefix))
        .and_then(|start| start.split_once('='))
        .is_some_and(|(key, _)| harmless_key(&key.to_ascii_lowercase()))
}

/// Whether `key`, in lower case, is one whose value git only records or
/// shows ([`HARMLESS_KEYS`], [`HARMLESS_SECTIONS`]).
fn harmless_key(key: &str) -> bool {
    HARMLESS_KEYS.contains(&key)
        || HARMLESS_SECTIONS.iter().any(|section| {
            key.strip_prefix(section)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|name| !name.is_empty())
        })
}

/// git config keys whose value is a name or an address git only records:
/// it never runs it, reads a file from it or takes a command from it.
const HARMLESS_KEYS: [&str; 6] = [
    "user.name",
    "user.email",
    "author.name",
    "author.email",
    "committer.name",
    "committer.email",
];

/// git config sections every key of which is a colour or a hint shown or
/// not.
const HARMLESS_SECTIONS: [&str; 2] = ["color", "advice"];

/// The end of the key of a git config setting that names a file (`.path`, in
/// lower case), as `includeIf.<condition>.path` ends.
const PATH_KEY: &str = ".path";

/// Why git config from a file, or a folder git looks for one in, that is not
/// the workspace's is code the guard does not read.
const GIT_CONFIG_FILE: &str = "takes git config from a file the guard does not read";

/// Why a repository outside the workspace, or one only known when it runs,
/// is code the guard does not read: git reads its config, which can run a
/// command.
const GIT_REPOSITORY: &str = "takes git config from a repository the guard does not read";

/// Why git's programs from a folder outside the workspace are code the guard
/// does not read.
const GIT_EXEC_PATH_OUTSIDE: &str = "runs git programs from a folder the guard does not read";

/// git config keys whose value git runs as a command.
const EXEC_CONFIG_KEYS: [&str; 11] = [
    "core.pager",
    "core.editor",
    "core.sshcommand",
    "core.fsmonitor",
    "core.hookspath",
    "core.askpass",
    "sequence.editor",
    "diff.external",
    "credential.helper",
    "gpg.program",
    "uploadpack.packobjectshook",
];

/// Whether `git clean` is left a dry run by its options. git reads them in
/// order, so the last of `-n`, `--dry-run` and `--no-dry-run` wins, each
/// also given as a prefix (`--dry`, `--no-d`); a prefix of `--no-` names
/// several options, so git refuses it, and it is read as a dry run off. The
/// value of `-e`/`--exclude` is not an option: in `-enx` and in `-e -n` the
/// `n` is a pattern.
fn git_dry_run(args: &[Arg]) -> bool {
    let mut dry = false;
    let mut words = args.iter().filter_map(Arg::known);
    while let Some(text) = words.next() {
        if text == "--" {
            break;
        }
        if text.starts_with("--") {
            if git_long(text, "dry-run") {
                dry = true;
            } else if git_long(text, "no-dry-run") {
                dry = false;
            } else if !text.contains('=') && git_long(text, "exclude") {
                words.next();
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            if !bundle.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let (options, pattern) = bundle.split_once('e').unwrap_or((bundle, ""));
            if options.contains('n') {
                dry = true;
            }
            if bundle.contains('e') && pattern.is_empty() {
                words.next();
            }
        }
    }
    dry
}

/// A git option: as [`has_flag`], and also a long option given as a prefix
/// of it, as git takes one (`--h` is `--hard`, see [`git_long`]).
fn git_flag(args: &[Arg], short: Option<char>, long: Option<&str>) -> bool {
    has_flag(args, short, long)
        || long.is_some_and(|long| {
            args.iter()
                .filter_map(Arg::known)
                .take_while(|text| *text != "--")
                .any(|text| git_long(text, long))
        })
}
