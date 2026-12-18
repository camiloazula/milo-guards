//! The rules about what a program loads before it runs its script.
//!
//! They cover Ruby's, Perl's and Java's loaders, and preloaded files and
//! libraries.

use std::rc::Rc;

use milo_guards_core::reasons::UNREAD;

use super::runs::{PathKind, TempFolders};
use super::{Checker, MOST_OPTION_VALUES};
use crate::finding_message::Message;
use crate::launch::{
    has_shell_syntax, is_node, java_loads, loads_ruby_libraries, option_loads, options,
    rubyopt_loads, spec_loads, testopts_loads, InterpreterOptions, Load,
};
use crate::unit::{Arg, Unit};
use crate::{path, Rule, Shell};

/// Returns the files the interpreter `key` loads before its script.
///
/// These are:
/// - node's (and `tsx`'s and `ts-node`'s) `-r`, `--require`, `--import`,
///   `--loader` and `--experimental-loader` before the script;
/// - php's `auto_prepend_file`;
/// - the libraries ruby's `-r` and perl's `-M` load;
/// - bun's and deno's `--preload`, `-r`, `--require` and `--import` anywhere
///   before a `--`.
pub(super) fn preloaded(key: &str, args: &[Arg], shell: Shell, semicolon: bool) -> Vec<Arg> {
    if is_node(key) || key == "php" {
        return options(key, args).preloads;
    }
    if loads_ruby_libraries(key) || key == "perl" {
        return libraries(key, &options(key, args), shell, semicolon);
    }
    if key != "bun" && key != "deno" {
        return Vec::new();
    }
    const LOADS: [&str; 4] = ["--preload", "-r", "--require", "--import"];
    let mut found = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        if LOADS.contains(&text) {
            found.extend(iter.next().cloned());
        } else if let Some((option, value)) = text.split_once('=') {
            if LOADS.contains(&option) {
                found.push(Arg::Known(value.to_string()));
            }
        }
    }
    found
}

/// Returns the files ruby's `-r` and perl's `-M` may load:
///
/// - the library looked up in each `-I` folder, with its extension (`-r s` is
///   `s.rb`, `-MFoo::Bar=x` is `Foo/Bar.pm`)
/// - for ruby, a path from where the line is (`-r ./s`, `-r/tmp/s.rb`)
fn libraries(key: &str, read: &InterpreterOptions, shell: Shell, semicolon: bool) -> Vec<Arg> {
    let mut found = Vec::new();
    let includes = include_folders(key, read, semicolon);
    // Each library is looked up in each folder: past a count of those the
    // lookups are too many to place, and what is loaded is dynamic.
    if read.requires.len().saturating_mul(includes.len()) > MOST_LOOKUPS {
        found.push(Arg::Unknown("the libraries and load paths".to_string()));
        if loads_ruby_libraries(key) {
            found.extend(includes);
        }
        return found;
    }
    for library in &read.requires {
        let Some(text) = library.known() else {
            found.push(library.clone());
            continue;
        };
        let name = if key == "perl" {
            let name = text
                .trim_start_matches('-')
                .split(['=', ' '])
                .next()
                .unwrap_or_default();
            format!("{}.pm", name.replace("::", "/"))
        } else if path::extension(text, shell) == Some("rb") {
            text.to_string()
        } else {
            format!("{text}.rb")
        };
        let path = loads_ruby_libraries(key) && ruby_path(&name);
        if path {
            found.push(Arg::Known(name));
            continue;
        }
        for folder in &includes {
            found.push(match folder.known() {
                Some(folder) => Arg::Known(format!("{}/{name}", folder.trim_end_matches('/'))),
                None => folder.clone(),
            });
        }
    }
    // The folders `-I` puts first are where the code a library may name is.
    if loads_ruby_libraries(key) {
        found.extend(includes);
    }
    found
}

/// The most library lookups in folders of a line that are placed one by one.
///
/// A lookup is a `-r` times a `-I`.
const MOST_LOOKUPS: usize = 256;

/// Returns the folders of the `-I`s of ruby and its kin.
///
/// Each value is a list of them (`-Ilib:test`, `;` on Windows). Perl's is
/// one.
fn include_folders(key: &str, read: &InterpreterOptions, semicolon: bool) -> Vec<Arg> {
    let separator = if semicolon { ';' } else { ':' };
    read.includes
        .iter()
        .flat_map(|folder| match folder.known() {
            Some(list) if loads_ruby_libraries(key) => list
                .split(separator)
                .filter(|part| !part.is_empty())
                .map(|part| Arg::Known(part.to_string()))
                .collect::<Vec<_>>(),
            _ => vec![folder.clone()],
        })
        .collect()
}

/// Why a variable Ruby loads code through is code the guard does not read.
const LOADS_THROUGH: &str = "loads code through the environment that the guard does not read";

/// Why a library, a load path or a project file outside the workspace is risky.
///
/// It is code the guard does not read.
pub(super) const LOADS_OUTSIDE: &str = "loads Ruby code from outside the workspace";

/// Why a Perl module found by `PERL5LIB` or `PERLLIB` outside the workspace is risky.
///
/// It is code the guard does not read.
const PERL_OUTSIDE: &str = "loads Perl code from outside the workspace";

/// Why `PERL5OPT` and `PERL5DB` leave a line unknown.
///
/// They make Perl load a module or run code first.
const PERL_LOADS: &str = "loads Perl code the guard does not read";

/// Why a script run by its path from outside the workspace is risky.
///
/// A shell or a cmdlet runs it, and it is code the guard does not read.
pub(super) const SCRIPT_OUTSIDE: &str = "runs a script outside the workspace";

/// Why a version manager pointed at a folder outside the workspace is risky.
///
/// It is code the guard does not read. The shim it runs hands the program to
/// what is there.
const MANAGER_OUTSIDE: &str = "runs a program a version manager takes from outside the workspace";

/// Returns whether the template `location` is fetched from the network.
///
/// It is fetched when it is a URL of `http:` or `https:`, its scheme in any case.
fn is_fetched(location: &str) -> bool {
    location
        .split_once(':')
        .is_some_and(|(scheme, _)| matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https"))
}

/// Returns whether `name`, a library of Ruby, is a path.
///
/// Ruby's `require` expands a `~` and reads an absolute name as it is. A path
/// is rooted, home-relative or `./`-relative, has a drive or is a share. It
/// is also one a `..` leaves the folder it is looked up in.
pub(super) fn ruby_path(name: &str) -> bool {
    // A `..` that cancels a folder before it is no path (`net/../json`), one
    // that leaves the folder a library is looked up in is
    // (`x/../../../tmp/evil`).
    let mut depth = 0usize;
    let mut leaves = false;
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if depth == 0 => leaves = true,
            ".." => depth -= 1,
            _ => depth += 1,
        }
    }
    leaves
        || name.starts_with(['/', '~', '\\'])
        || name.starts_with("./")
        || name.starts_with(".\\")
        || path::drive_of(name).is_some()
}

impl Checker<'_> {
    /// Judges the variables Ruby and its tools, and Perl, load code through.
    ///
    /// Any program may hand them to a Ruby or a Perl it starts. The variable
    /// `RUBYOPT` is read for the libraries and load paths it names (`-r`, `-I`,
    /// `--require`). Its other options change nothing about what is loaded, so
    /// they are let be. The others are read for the folders and files they
    /// name. A path outside the workspace, an option the guard cannot place and
    /// a dynamic value are code it does not read. The variable `RAKEOPT` holds
    /// rake's options, which the guard does not place.
    pub(super) fn judge_ruby_loaders(&mut self, unit: &Unit, key: &str) {
        // Windows reads the names of variables in any case, a POSIX machine
        // as written.
        let windows = unit.shell != Shell::Posix || self.resolver.windows_machine();
        // Each is read for every unit: at most as many as a line notes.
        let overflow = unit.argument_variables.ruby_overflow();
        if overflow.same_case || (overflow.other_case && windows) {
            self.add_finding(Rule::Unknown, LOADS_THROUGH, None);
        }
        for (name, value) in unit.argument_variables.ruby_values() {
            self.judge_ruby_loader_value(unit, key, name, value, windows);
            // The template runs in the unit, or in the body of the function
            // it calls.
            if name.eq_ignore_ascii_case("LOCATION")
                && (crate::launch::runs_template(key, &unit.args)
                    || (self.has_templates() && self.split.defines_function(key)))
            {
                self.judge_location_template(value);
            }
        }
    }

    /// Returns whether a unit of the line runs a template task, found once.
    ///
    /// It is asked only of a call to a function.
    fn has_templates(&self) -> bool {
        self.runs_template_task.get().unwrap_or_else(|| {
            let found = self.split.units().iter().any(|unit| {
                unit.key()
                    .is_some_and(|key| crate::launch::runs_template(&key, &unit.args))
            });
            self.runs_template_task.set(Some(found));
            found
        })
    }

    /// Judges the template `LOCATION` that a template task on the line runs.
    ///
    /// `value` is that `LOCATION`. It is a download when it is a URL, and code
    /// the guard does not read otherwise. This matches how `rails
    /// app:template` is judged where it starts, for a function that holds it
    /// or an action that runs later.
    fn judge_location_template(&mut self, value: &Arg) {
        match value.known() {
            Some(text) if text.trim().is_empty() => {}
            Some(text) if is_fetched(text) => {
                self.add_finding(Rule::RunDownloaded, Message::run_downloaded(), None);
            }
            Some(_) => self.add_finding(Rule::Unknown, UNREAD, None),
            None => self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value)),
        }
    }

    /// Reads one value of a Ruby loader variable, as [`Self::judge_ruby_loaders`] does.
    ///
    /// The line gives the value `value` of the variable `name` to a program, by
    /// setting it, or for rake as an argument (`rake NAME=VALUE`). The flag
    /// `windows` is whether the machine reads the names of variables in any
    /// case.
    pub(super) fn judge_ruby_loader_value(
        &mut self,
        unit: &Unit,
        key: &str,
        name: &str,
        value: &Arg,
        windows: bool,
    ) {
        let separator = if windows { ';' } else { ':' };
        let rake = crate::launch::runs_rake(key, &unit.args);
        let Some(loader) = crate::unit::ruby_loader(name, crate::unit::names_on(windows)) else {
            return;
        };
        // `TEST` and `SPEC` name what rake's test tasks run, and are read by
        // no other program.
        if matches!(loader, "TEST" | "SPEC") {
            return self.judge_rake_test_files(unit, key, value);
        }
        let Some(text) = value.known() else {
            self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value));
            return;
        };
        match loader {
            // Perl's options load modules, and its debugger variable is code:
            // neither is read.
            "PERL5OPT" | "PERL5DB" => {
                if !text.trim().is_empty() {
                    self.add_finding(Rule::Unknown, PERL_LOADS, Some(value));
                }
            }
            "RAKEOPT" => {
                if rake && !text.trim().is_empty() {
                    self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value));
                }
            }
            // The file RubyGems evaluates is a project (see
            // `launch::read::wrappers::project_folders`).
            "RUBYGEMS_GEMDEPS" => {}
            // JRuby's and TruffleRuby's are read as `RUBYOPT` is: a
            // switch of theirs the guard cannot place (`-J…`) is unknown.
            "RUBYOPT" | "JRUBY_OPTS" | "TRUFFLERUBYOPT" => match rubyopt_loads(text) {
                None => self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value)),
                Some(loads) => self.judge_loads(unit, &loads, separator),
            },
            // The options of rspec, of rake's test task, and of a JVM are many.
            // Only the ones that load code are read, and the others change
            // nothing about what is loaded.
            "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT" => {
                // rake's test task hands its value to `sh` in the line that
                // runs the tests, and its loader requires each word that is no
                // option.
                match &*self.option_loads(loader, text) {
                    Some(loads) => self.judge_loads(unit, loads, separator),
                    None => self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value)),
                }
            }
            "JAVA_TOOL_OPTIONS" | "_JAVA_OPTIONS" | "JDK_JAVA_OPTIONS" | "JAVA_OPTS" => {
                match java_loads(text) {
                    Some(loads) => self.judge_loads(unit, &loads, separator),
                    None => self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value)),
                }
            }
            _ => {
                let setting = LoaderSetting {
                    program: key,
                    name,
                    loader,
                };
                self.judge_loader_folders(unit, &setting, text, separator);
            }
        }
    }

    /// Notes the files `TEST` or `SPEC`, given `value`, tell rake's test tasks to run.
    ///
    /// It does so when the program `key` is rake.
    fn judge_rake_test_files(&mut self, unit: &Unit, key: &str, value: &Arg) {
        if !crate::launch::runs_rake(key, &unit.args) {
            return;
        }
        match value.known() {
            Some(text) if !has_shell_syntax(text) => {
                self.judge_runs_outside(
                    unit,
                    value,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    PathKind::File,
                );
            }
            _ => self.add_finding(Rule::Unknown, LOADS_THROUGH, Some(value)),
        }
    }

    /// Judges the folders a loader variable, set to `text`, loads code from.
    ///
    /// The folders are the paths `separator` parts `text` into.
    fn judge_loader_folders(
        &mut self,
        unit: &Unit,
        setting: &LoaderSetting<'_>,
        text: &str,
        separator: char,
    ) {
        let LoaderSetting {
            program: key,
            name,
            loader,
        } = *setting;
        let manager = loader == crate::unit::VERSION_MANAGER;
        // The folders of `nvm` and `sdkman` hold the scripts a
        // line sources and the shell functions `nvm` and `sdk`
        // run; no other program reads them.
        if manager && crate::unit::manager_sources(name) && !crate::unit::manager_reads(name, key) {
            return;
        }
        let why = if manager {
            MANAGER_OUTSIDE
        } else if matches!(loader, "PERL5LIB" | "PERLLIB") {
            PERL_OUTSIDE
        } else {
            LOADS_OUTSIDE
        };
        for path in text.split(separator).filter(|path| !path.is_empty()) {
            // The folder a manager is in without the variable is
            // no other one.
            if manager && self.is_in_manager_home(unit, name, path) {
                continue;
            }
            let path = Arg::Known(path.to_string());
            self.judge_runs_outside(unit, &path, TempFolders::Refused, why, PathKind::Folder);
        }
    }

    /// Returns what the options `text` of the loader `loader` load, worked out once.
    ///
    /// `loader` is `SPEC_OPTS`, `RUBOCOP_OPTS`, or one of rake's test task.
    /// The answer is as [`spec_loads`] and the like give it. It is worked out
    /// once for the value, since every command after it sees it. A pattern in
    /// it is expanded to as many as [`MOST_OPTION_VALUES`] paths. The values
    /// kept are the last few. A line sees at most as many as it notes at once.
    /// So one that is dropped is worked out again only after as many other
    /// values were.
    fn option_loads(
        &mut self,
        loader: &'static str,
        text: &str,
    ) -> Rc<Option<Vec<(Load, String)>>> {
        if let Some(found) = self.option_loads.get(&(loader, text.to_string())) {
            return Rc::clone(found);
        }
        let loads = Rc::new(match loader {
            "SPEC_OPTS" => spec_loads(text),
            "RUBOCOP_OPTS" => option_loads("rubocop", text),
            _ => testopts_loads(text),
        });
        if self.option_loads.len() >= MOST_OPTION_VALUES {
            self.option_loads.clear();
        }
        self.option_loads
            .insert((loader, text.to_string()), Rc::clone(&loads));
        loads
    }

    /// Judges the libraries, folders and files an option list loads.
    ///
    /// Each comes as its [`Load`] and text:
    /// - a library by name is one of the installed ones;
    /// - a path or a folder outside the workspace is code the guard does not
    ///   read, a temporary folder too;
    /// - a file or a folder is judged by where it is, whatever its spelling.
    fn judge_loads(&mut self, unit: &Unit, loads: &[(Load, String)], separator: char) {
        for (kind, load) in loads {
            // A library by name is one of the installed ones.
            if *kind == Load::Library && !ruby_path(load) {
                continue;
            }
            let parts: Vec<&str> = if *kind == Load::List {
                load.split(separator).collect()
            } else {
                vec![load.as_str()]
            };
            for part in parts.into_iter().filter(|part| !part.is_empty()) {
                let part = Arg::Known(part.to_string());
                self.judge_runs_outside(
                    unit,
                    &part,
                    TempFolders::Refused,
                    LOADS_OUTSIDE,
                    if *kind == Load::File {
                        PathKind::File
                    } else {
                        PathKind::Folder
                    },
                );
            }
        }
    }

    /// Returns whether `path` is or is in the manager's default programs folder.
    ///
    /// `path` is the value of the version manager's variable `name`. The default
    /// folder is where the manager keeps its programs (`$HOME/.pyenv`).
    fn is_in_manager_home(&self, unit: &Unit, name: &str, path: &str) -> bool {
        let Some(home) = crate::unit::manager_home(name) else {
            return false;
        };
        match (
            self.resolver.absolute(path, unit.shell),
            self.resolver.absolute(home, unit.shell),
        ) {
            (Some(path), Some(home)) => path.starts_with(home),
            _ => false,
        }
    }
}

/// A loader variable a line gives a program (see
/// [`Checker::judge_ruby_loader_value`]).
#[derive(Clone, Copy)]
struct LoaderSetting<'a> {
    /// The program it is given to.
    program: &'a str,
    /// The variable as the line names it.
    name: &'a str,
    /// The loader it is, its name as the machine reads it.
    loader: &'a str,
}
