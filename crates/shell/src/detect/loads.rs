//! The rules about what a program loads before it runs its script: Ruby's,
//! Perl's and Java's loaders, preloaded files and libraries.

use std::rc::Rc;

use milo_guards_core::reasons::UNREAD;

use super::runs::{PathKind, TempFolders};
use super::{Checker, MOST_OPTION_VALUES};
use crate::finding_message::Message;
use crate::launch::{is_node, loads_ruby_libraries, options, Options};
use crate::unit::{Arg, Unit};
use crate::{path, Rule, Shell};

/// The files the interpreter `key` loads before its script.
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

/// The files ruby's `-r` and perl's `-M` may load: the library looked up in
/// each `-I` folder, with its extension (`-r s` is `s.rb`, `-MFoo::Bar=x` is
/// `Foo/Bar.pm`), and for ruby a path (`-r ./s`, `-r/tmp/s.rb`) from where
/// the line is.
fn libraries(key: &str, read: &Options, shell: Shell, semicolon: bool) -> Vec<Arg> {
    let mut found = Vec::new();
    let includes = include_folders(key, read, semicolon);
    // Each library is looked up in each folder: past a count of those the
    // lookups are too many to place, and what is loaded is only known when
    // it runs.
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

/// The most lookups of libraries in folders (`-r` times `-I`) of a line that
/// are placed one by one.
const MOST_LOOKUPS: usize = 256;

/// The folders of the `-I`s of ruby and its kin, each value being a list of
/// them (`-Ilib:test`, `;` on Windows); perl's is one.
fn include_folders(key: &str, read: &Options, semicolon: bool) -> Vec<Arg> {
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

/// Why a library, a load path or a project file outside the workspace is
/// code the guard does not read.
pub(super) const LOADS_OUTSIDE: &str = "loads Ruby code from outside the workspace";

/// Why a Perl module found by `PERL5LIB` or `PERLLIB` outside the workspace
/// is code the guard does not read.
const PERL_OUTSIDE: &str = "loads Perl code from outside the workspace";

/// Why `PERL5OPT` and `PERL5DB`, which make Perl load a module or run code
/// first, leave a line unknown.
const PERL_LOADS: &str = "loads Perl code the guard does not read";

/// Why a script a shell or a cmdlet runs by its path, from outside the
/// workspace, is code the guard does not read.
pub(super) const SCRIPT_OUTSIDE: &str = "runs a script outside the workspace";

/// Why a folder a version manager is pointed at outside the workspace is
/// code the guard does not read: the shim it runs hands the program to what
/// is there.
const MANAGER_OUTSIDE: &str = "runs a program a version manager takes from outside the workspace";

/// What a value an option list holds names that is loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Load {
    /// A library, by name or by path (`-r`): a name is one of the installed
    /// ones.
    Library,
    /// A list of folders (`-I`), split at the separator of the machine.
    List,
    /// A file, whatever its spelling: judged by where it is.
    File,
    /// A folder or a pattern of files, whatever its spelling: judged by where
    /// it is, a folder that holds the workspace not the workspace's.
    Folder,
}

/// What `RUBYOPT`, a list of the switches Ruby takes, loads: each library
/// its `-r` and `--require` name, and each list of folders its `-I` does, as
/// its [`Load`] and text. Its switches that change nothing
/// about what is loaded are let be (`-w`, `-v`, `-d`, `-W` and its level,
/// `--yjit`, `--enable`, `--disable`, and the like); `None` for any other
/// switch, which the guard cannot place.
pub(crate) fn rubyopt_loads(text: &str) -> Option<Vec<(Load, String)>> {
    let mut found = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(library) = word.strip_prefix("--require=") {
            found.push((Load::Library, library.to_string()));
        } else if word == "--require" {
            found.push((Load::Library, words.next()?.to_string()));
        } else if word == "--enable" || word == "--disable" {
            words.next();
        } else if word.starts_with("--") {
            let harmless = [
                "--debug",
                "--verbose",
                "--yjit",
                "--rjit",
                "--zjit",
                "--jit",
            ]
            .iter()
            .any(|name| word.starts_with(name))
                || word.starts_with("--enable=")
                || word.starts_with("--disable=")
                || word.starts_with("--enable-")
                || word.starts_with("--disable-");
            if !harmless {
                return None;
            }
        } else {
            let bundle = word.strip_prefix('-').filter(|bundle| !bundle.is_empty())?;
            let mut next = 0;
            for (at, letter) in bundle.char_indices() {
                if at < next {
                    continue;
                }
                let rest = &bundle[at + letter.len_utf8()..];
                match letter {
                    'w' | 'v' | 'd' => {}
                    'W' => {
                        next = at + 1 + crate::launch::ruby_tail('W', rest)?;
                    }
                    'r' | 'I' => {
                        let value = if rest.is_empty() { words.next()? } else { rest };
                        let kind = if letter == 'I' {
                            Load::List
                        } else {
                            Load::Library
                        };
                        found.push((kind, value.to_string()));
                        break;
                    }
                    _ => return None,
                }
            }
        }
    }
    Some(found)
}

/// Whether `text`, a value a program hands to a shell or splits as one,
/// holds what a shell reads: a substitution, a list or a pipeline, a
/// redirect, a quote, an escape or a line break. The guard does not read it
/// as a shell would.
fn has_shell_syntax(text: &str) -> bool {
    text.contains([
        '$', '`', ';', '&', '|', '<', '>', '(', ')', '\\', '"', '\'', '\n', '\r',
    ])
}

/// What an option list of rspec (`SPEC_OPTS`) loads.
///
/// It is given as [`rubyopt_loads`] gives it. It holds:
/// - the libraries its `-r` and `--require` name, with the starts of the long
///   names, and a bundle of flags that ends in one;
/// - the folders of `-I`;
/// - the file of options `-O` and `--options` read;
/// - the spec files it is given.
///
/// rspec has many options that load nothing, so any other word is let be, as
/// the `-f` of a format is. `None` for a value a shell or `Shellwords` would
/// split differently.
pub(crate) fn spec_loads(text: &str) -> Option<Vec<(Load, String)>> {
    option_loads("rspec", text)
}

/// What an option list of the tool `key` loads, as [`spec_loads`] says.
///
/// `key` is `rspec`, or `rubocop` for its `RUBOCOP_OPTS`, which it reads as
/// more arguments. `None` too for a word the options of the tool make only
/// known when it runs, such as a pattern whose braces are not read.
pub(crate) fn option_loads(key: &str, text: &str) -> Option<Vec<(Load, String)>> {
    if has_shell_syntax(text) {
        return None;
    }
    let words: Vec<Arg> = text
        .split_whitespace()
        .map(|word| Arg::Known(word.to_string()))
        .collect();
    let read = crate::launch::tool_loads(key, &words)?;
    let mut found = Vec::new();
    for (args, kind) in [
        (read.libraries, Load::Library),
        (read.paths, Load::List),
        (read.places, Load::Folder),
        (read.files, Load::Folder),
    ] {
        for arg in args {
            found.push((kind, arg.known()?.to_string()));
        }
    }
    Some(found)
}

/// What the `TESTOPTS` of rake's test task loads: what [`spec_loads`] gives,
/// and each word that is no option, which the test loader requires as a file.
pub(crate) fn testopts_loads(text: &str) -> Option<Vec<(Load, String)>> {
    let mut found = spec_loads(text)?;
    found.extend(
        text.split_whitespace()
            .filter(|word| !word.starts_with('-'))
            .map(|word| (Load::File, word.to_string())),
    );
    Some(found)
}

/// What an option list of the JVM loads, as [`rubyopt_loads`] gives it.
///
/// The lists are `JAVA_TOOL_OPTIONS`, `JAVA_OPTS` and the like. They load the
/// agents (`-javaagent:`, `-agentpath:`). They also load the folders and
/// files of the class path, the module path, the boot class path and a file
/// of options. Any other option loads nothing the guard reads, except these,
/// which load code from a place it cannot read (`None`):
/// - a file of options (`@FILE`);
/// - an agent or a native library by name (`-agentlib:`, `-Xrun`);
/// - the modules patched or upgraded by a path list (`--patch-module`,
///   `--upgrade-module-path`);
/// - a boot class path of a form it does not read;
/// - a word a launcher script may hand to a shell (`$`, a backtick, a list
///   or a redirect).
pub(crate) fn java_loads(text: &str) -> Option<Vec<(Load, String)>> {
    // The JVM reads quotes itself, and runs the command of the options that
    // name one when it fails; the launchers (JRuby's among them) read the
    // value as shell words.
    if text.contains([
        '"', '\'', '$', '`', ';', '&', '|', '<', '>', '(', ')', '\n', '\r',
    ]) || text.contains("-XX:OnOutOfMemoryError=")
        || text.contains("-XX:OnError=")
    {
        return None;
    }
    const JOINED: [&str; 8] = [
        "-javaagent:",
        "-agentpath:",
        "-Xbootclasspath/a:",
        "-Xbootclasspath/p:",
        "-Xbootclasspath:",
        "-XX:VMOptionsFile=",
        "-XX:Flags=",
        "--class-path=",
    ];
    const NEXT: [&str; 5] = ["-cp", "-classpath", "--class-path", "-p", "--module-path"];
    // The options whose value the guard does not read as a path.
    const UNREAD: [&str; 6] = [
        "@",
        "-agentlib:",
        "-Xrun",
        "-Xbootclasspath",
        "--patch-module",
        "--upgrade-module-path",
    ];
    let mut found = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(value) = JOINED.iter().find_map(|name| word.strip_prefix(name)) {
            // `-javaagent:PATH=OPTIONS`: the options are not the path.
            let value = if word.starts_with("-javaagent:") || word.starts_with("-agentpath:") {
                value.split('=').next().unwrap_or(value)
            } else {
                value
            };
            found.push((Load::List, value.to_string()));
        } else if UNREAD.iter().any(|name| word.starts_with(name)) {
            return None;
        } else if let Some(value) = word.strip_prefix("--module-path=") {
            found.push((Load::List, value.to_string()));
        } else if NEXT.contains(&word) {
            found.extend(words.next().map(|value| (Load::List, value.to_string())));
        }
    }
    Some(found)
}

/// Whether the template `location` is fetched from the network (a URL of
/// `http:` or `https:`, its scheme in any case).
fn is_fetched(location: &str) -> bool {
    location
        .split_once(':')
        .is_some_and(|(scheme, _)| matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https"))
}

/// Whether `name`, a library of Ruby, is a path.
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
    /// Any program may hand them to a Ruby or a Perl it starts. `RUBYOPT` is
    /// read for the libraries and load paths it names (`-r`, `-I`,
    /// `--require`). Its other options change nothing about what is loaded,
    /// so they are let be. The others are read for the folders and files they
    /// name. A path outside the workspace, an option the guard cannot place
    /// and a value only known when it runs are code it does not read.
    /// `RAKEOPT` is rake's options, which it does not place.
    pub(super) fn ruby_loaders(&mut self, unit: &Unit, key: &str) {
        // Windows reads the names of variables in any case, a POSIX machine
        // as written.
        let windows = unit.shell != Shell::Posix || self.resolver.windows_machine();
        // Each is read for every unit: at most as many as a line notes.
        let (over, over_other) = unit.argument_variables.ruby_overflow();
        if over || (over_other && windows) {
            self.add(Rule::Unknown, LOADS_THROUGH, None);
        }
        for (name, value) in unit.argument_variables.ruby_values() {
            self.ruby_loader_value(unit, key, name, value, windows);
            // The template runs in the unit, or in the body of the function
            // it calls.
            if name.eq_ignore_ascii_case("LOCATION")
                && (crate::launch::runs_template(key, &unit.args)
                    || (self.has_templates() && self.split.definitions.defines_function(key)))
            {
                self.location_template(value);
            }
        }
    }

    /// Whether a unit of the line runs a template task, found once (asked only
    /// of a call to a function).
    fn has_templates(&self) -> bool {
        self.templates.get().unwrap_or_else(|| {
            let found = self.split.output.units.iter().any(|unit| {
                unit.key()
                    .is_some_and(|key| crate::launch::runs_template(&key, &unit.args))
            });
            self.templates.set(Some(found));
            found
        })
    }

    /// The template `LOCATION` runs where the line has a template task.
    ///
    /// `value` is that `LOCATION`. It is a download when it is a URL, and code
    /// the guard does not read otherwise. This matches how `rails
    /// app:template` is judged where it starts, for a function that holds it
    /// or an action that runs later.
    fn location_template(&mut self, value: &Arg) {
        match value.known() {
            Some(text) if text.trim().is_empty() => {}
            Some(text) if is_fetched(text) => {
                self.add(Rule::RunDownloaded, Message::run_downloaded(), None);
            }
            Some(_) => self.add(Rule::Unknown, UNREAD, None),
            None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
        }
    }

    /// Reads one value of a Ruby loader variable, as [`Self::ruby_loaders`] does.
    ///
    /// The line gives the value `value` of the variable `name` to a program,
    /// by setting it, or for rake as an argument (`rake NAME=VALUE`).
    /// `windows` is whether the machine reads the names of variables in any
    /// case.
    pub(super) fn ruby_loader_value(
        &mut self,
        unit: &Unit,
        key: &str,
        name: &str,
        value: &Arg,
        windows: bool,
    ) {
        let separator = if windows { ';' } else { ':' };
        let rake = crate::launch::runs_rake(key, &unit.args);
        let Some(loader) = crate::unit::ruby_loader(name, windows) else {
            return;
        };
        // `TEST` and `SPEC` name what rake's test tasks run, and are read by
        // no other program.
        if matches!(loader, "TEST" | "SPEC") {
            if !rake {
                return;
            }
            match value.known() {
                Some(text) if !has_shell_syntax(text) => {
                    self.runs_outside(
                        unit,
                        value,
                        TempFolders::Refused,
                        LOADS_OUTSIDE,
                        PathKind::File,
                    );
                }
                _ => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
            }
            return;
        }
        let Some(text) = value.known() else {
            self.add(Rule::Unknown, LOADS_THROUGH, Some(value));
            return;
        };
        match loader {
            // Perl's options load modules, and its debugger variable is code:
            // neither is read.
            "PERL5OPT" | "PERL5DB" => {
                if !text.trim().is_empty() {
                    self.add(Rule::Unknown, PERL_LOADS, Some(value));
                }
            }
            "RAKEOPT" => {
                if rake && !text.trim().is_empty() {
                    self.add(Rule::Unknown, LOADS_THROUGH, Some(value));
                }
            }
            // The file RubyGems evaluates is a project (see
            // `launch::read::wrappers::project_folders`).
            "RUBYGEMS_GEMDEPS" => {}
            // JRuby's and TruffleRuby's are read as `RUBYOPT` is: a
            // switch of theirs the guard cannot place (`-J…`) is unknown.
            "RUBYOPT" | "JRUBY_OPTS" | "TRUFFLERUBYOPT" => match rubyopt_loads(text) {
                None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
                Some(loads) => self.runs_loads(unit, &loads, separator),
            },
            // The options of rspec and of rake's test task, and of a JVM,
            // are many; only the ones that load code are read, and the
            // others change nothing about what is loaded.
            "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT" => {
                // rake's test task hands its value to `sh` in the line that
                // runs the tests, and its loader requires each word that is no
                // option.
                match &*self.option_loads(loader, text) {
                    Some(loads) => self.runs_loads(unit, loads, separator),
                    None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
                }
            }
            "JAVA_TOOL_OPTIONS" | "_JAVA_OPTIONS" | "JDK_JAVA_OPTIONS" | "JAVA_OPTS" => {
                match java_loads(text) {
                    Some(loads) => self.runs_loads(unit, &loads, separator),
                    None => self.add(Rule::Unknown, LOADS_THROUGH, Some(value)),
                }
            }
            _ => {
                let manager = loader == crate::unit::VERSION_MANAGER;
                // The folders of `nvm` and `sdkman` hold the scripts a
                // line sources and the shell functions `nvm` and `sdk`
                // run; no other program reads them.
                if manager
                    && crate::unit::manager_sources(name)
                    && !crate::unit::manager_reads(name, key)
                {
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
                    if manager && self.in_manager_home(unit, name, path) {
                        continue;
                    }
                    let path = Arg::Known(path.to_string());
                    self.runs_outside(unit, &path, TempFolders::Refused, why, PathKind::Folder);
                }
            }
        }
    }

    /// What the options `text` of the loader `loader` load, worked out once.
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
    fn runs_loads(&mut self, unit: &Unit, loads: &[(Load, String)], separator: char) {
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
                self.runs_outside(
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

    /// Whether `path`, the value of the version manager's variable `name`, is
    /// the folder the manager keeps its programs in by default, or in it
    /// (`$HOME/.pyenv`).
    fn in_manager_home(&self, unit: &Unit, name: &str, path: &str) -> bool {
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
