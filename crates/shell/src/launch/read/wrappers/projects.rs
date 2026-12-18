//! The folders a runner works in and the program it runs from them.

use super::{
    bundle_command, bundle_word, folder_option, gem_file, gemfile_folder, locate, located,
    packages, rake_values, requires_bundler, uv_run, variable_values, CasedValue, RunnerOptions,
    ShortValue, WrapperWord, UV_VALUES,
};
use crate::unit::{Arg, ArgMarks, Unit};
use crate::Shell;
use std::rc::Rc;

/// Returns the unit a runner runs: the program at `program`, with the arguments after.
///
/// The program is taken as a package without its version.
pub(crate) fn running(unit: &Unit, key: &str, program: usize) -> Unit {
    let mut wrappers = unit.wrappers.clone();
    wrappers.push(key.to_string());
    Unit {
        arg_marks: ArgMarks::of_lookalikes(unit.lookalikes_after(program)),
        wrappers,
        stdin: unit.stdin.clone(),
        startup: Rc::clone(&unit.startup),
        depth: unit.depth,
        names: unit.names.clone(),
        line_part: unit.line_part.clone(),
        words: unit.words.after(program),
        ..Unit::new(
            unit.shell,
            without_version(&unit.args[program]),
            unit.args[program + 1..].to_vec(),
            unit.stage,
        )
    }
}

/// Returns what [`running`] gives where deno names the package as
/// `npm:rimraf@5`.
///
/// The program is the package.
pub(crate) fn running_package(unit: &Unit, key: &str, program: usize) -> Unit {
    let mut run = running(unit, key, program);
    if matches!(key, "deno" | "dx") {
        if let Arg::Known(text) = &run.program {
            let name = text.trim_start_matches("npm:");
            run.program = without_version(&Arg::Known(name.to_string()));
        }
    }
    if key == "hatch" {
        run.program = packages::hatch_command(&run.program);
    }
    run.program = packages::package_program(key, run.program);
    run
}

/// Returns the package a name with a version names, such as `rimraf@5` or
/// `@scope/tool@1.2`.
///
/// A path or a URL is left as it is.
pub(crate) fn without_version(program: &Arg) -> Arg {
    let Arg::Known(text) = program else {
        return program.clone();
    };
    if !text.starts_with('@') && text.contains(['/', '\\', ':']) {
        return program.clone();
    }
    let from = if text.starts_with('@') {
        text.find('/').map_or(text.len(), |at| at + 1)
    } else {
        0
    };
    match text[from..].find('@') {
        Some(at) if from + at > 0 => Arg::Known(text[..from + at].to_string()),
        _ => program.clone(),
    }
}

/// Returns the folder of the project a runner sets up from its file.
///
/// The runner runs the project's code: a `Gemfile` is Ruby, and uv builds a
/// project, running its build backend. The runners are:
/// - `bundle exec`, `install` and the like with `--gemfile DIR/Gemfile`
///   (`bundler`, and `BUNDLE_GEMFILE`);
/// - `uv run --project DIR` and `uv --directory DIR`, which finds the
///   project there.
///
/// Where the line names none, the folder is `.`, the one the line runs in:
/// that runner finds its project there. `None` for a runner that sets none
/// up.
pub(crate) fn project_folders(key: &str, unit: &Unit) -> Vec<CasedValue> {
    let mut found = project_folder(key, unit);
    // `RUBYGEMS_GEMDEPS` names the file RubyGems evaluates in any Ruby it
    // starts (`-`: the `Gemfile` found from the folder it runs in).
    if key != "uv" {
        let moved = ruby_moved(key, unit);
        // rake and rails load the project of the folder they run in.
        if super::super::interpreters::loads_rake_project(key, &unit.args) {
            let folder = moved.clone().unwrap_or_else(|| Arg::Known(".".to_string()));
            found.push(CasedValue {
                value: folder,
                other_case: false,
            });
        }
        for CasedValue { value, other_case } in variable_values(unit, "RUBYGEMS_GEMDEPS")
            .into_iter()
            .chain(rake_values(key, unit, "RUBYGEMS_GEMDEPS"))
        {
            let folder = match value.known() {
                Some("-") => moved.clone().unwrap_or_else(|| Arg::Known(".".to_string())),
                _ => joined(moved.as_ref(), gemfile_folder(&value), unit.shell),
            };
            found.push(CasedValue {
                value: folder,
                other_case,
            });
        }
    }
    found
}

/// Returns the folder the Ruby `key` runs in once every `-C` and `-X` moved it.
///
/// The moves start from the folder the line runs in. It is `None` when none
/// moves it. Each moves from where the one before it moved to.
pub(crate) fn ruby_moved(key: &str, unit: &Unit) -> Option<Arg> {
    if !super::super::interpreters::is_ruby(key) {
        return None;
    }
    let dirs = super::super::interpreters::options(key, &unit.args).dirs;
    // Past a count, the folders joined are too long to be read again for each
    // of them. Where it lands is dynamic.
    if dirs.len() > MOST_MOVES {
        return Some(Arg::Unknown("where ruby moves to".to_string()));
    }
    dirs.into_iter().fold(None, |moved: Option<Arg>, dir| {
        Some(joined(moved.as_ref(), dir, unit.shell))
    })
}

/// The most `-C`, `-X` and `-x` folders of a Ruby that are placed in turn.
pub(crate) const MOST_MOVES: usize = 32;

/// Returns `path` from the folder `moved` to, when one moved.
pub(super) fn joined(moved: Option<&Arg>, path: Arg, shell: Shell) -> Arg {
    match moved {
        Some(_) => crate::path::within(moved, &path, shell),
        None => path,
    }
}

/// Returns the folders of the projects a runner sets up (see [`project_folder`]'s reading).
///
/// Each tells whether it is only so when the machine reads the names of
/// variables in any case, as a Windows one does (see [`CasedValue`]). Such a
/// variable is named in another case than the one Ruby's tools read on a POSIX
/// machine.
pub(super) fn project_folder(key: &str, unit: &Unit) -> Vec<CasedValue> {
    // `gem install -g FILE` and `gem build FILE.gemspec` evaluate the file.
    if super::super::interpreters::is_gem(key) {
        if let Some(file) = gem_file(&unit.args) {
            return vec![same_case(gemfile_folder(&file))];
        }
    }
    // Any other program may start a Ruby that evaluates the `Gemfile` the
    // variable names. A binstub or a script that requires `bundler` or its
    // `bundler/setup` is among them. That Ruby evaluates the one of the
    // folder it runs in (after `-C`) when none is named.
    if !matches!(key, "uv" | "bundle" | "bundler") {
        return ruby_gemfile_folders(key, unit);
    }
    if key == "uv" {
        return uv_project_folder(key, unit);
    }
    bundle_project_folder(key, unit)
}

/// Returns what [`project_folder`] gives `bundle` and `bundler`, the program
/// `key`.
fn bundle_project_folder(key: &str, unit: &Unit) -> Vec<CasedValue> {
    let args = unit.args.as_slice();
    // `bundle exec CMD` and every other subcommand but `version`, `help`,
    // `config` and `init` set up the bundle the `Gemfile` names. So does no
    // subcommand (`install`). This holds past the version RubyGems lets a
    // gem's program be started at (`bundle _2.4.0_ exec`). `bundle init
    // --gemspec FILE` evaluates the gemspec.
    let values_list = packages::run_values(key).unwrap_or_default();
    let (rest, word) = bundle_word(args, values_list);
    let help = rest
        .iter()
        .any(|arg| matches!(arg.known(), Some("-h" | "--help")));
    // `-v` and `--version` are the version where a subcommand would stand:
    // after one they take a value (`add rails -v 7.0`).
    let version = rest
        .first()
        .is_some_and(|arg| matches!(arg.known(), Some("-v" | "--version")));
    if help || version {
        return Vec::new();
    }
    let own = if let Some((_, program)) = located(key, args) {
        let Some(own) = args.get(..program.unwrap_or(args.len())) else {
            return Vec::new();
        };
        own
    } else {
        match word.and_then(Arg::known).and_then(bundle_command) {
            Some("version" | "help" | "config") => return Vec::new(),
            Some("init") => {
                let gemspec = folder_option(
                    args,
                    &["--gemspec"],
                    ShortValue::NextWord,
                    value_words(values_list),
                );
                return gemspec
                    .map(|gemspec| same_case(gemfile_folder(&gemspec)))
                    .into_iter()
                    .collect();
            }
            _ => args,
        }
    };
    if let Some(gemfile) = folder_option(
        own,
        &["--gemfile"],
        ShortValue::NextWord,
        value_words(values_list),
    ) {
        return vec![same_case(gemfile_folder(&gemfile))];
    }
    let mut found: Vec<CasedValue> = variable_values(unit, "BUNDLE_GEMFILE")
        .into_iter()
        .map(|gemfile| CasedValue {
            value: gemfile_folder(&gemfile.value),
            other_case: gemfile.other_case,
        })
        .collect();
    if found.iter().all(|folder| folder.other_case) {
        found.push(same_case(Arg::Known(".".to_string())));
    }
    found
}

/// Returns how an option of `list` is read.
///
/// One in the list takes a value, and any other is a flag.
fn value_words(list: &'static [&'static str]) -> impl Fn(&str, Option<&Arg>) -> WrapperWord {
    move |text: &str, _: Option<&Arg>| {
        if list.contains(&text) {
            WrapperWord::Value
        } else {
            WrapperWord::Flag
        }
    }
}

/// Returns the folders of the `Gemfile` that a Ruby `key` may start evaluates.
///
/// It is the one `BUNDLE_GEMFILE` names, or the one of the folder it runs in
/// when it requires `bundler`.
fn ruby_gemfile_folders(key: &str, unit: &Unit) -> Vec<CasedValue> {
    let moved = ruby_moved(key, unit);
    let mut found: Vec<CasedValue> = variable_values(unit, "BUNDLE_GEMFILE")
        .into_iter()
        .chain(rake_values(key, unit, "BUNDLE_GEMFILE"))
        .map(|gemfile| CasedValue {
            value: joined(moved.as_ref(), gemfile_folder(&gemfile.value), unit.shell),
            other_case: gemfile.other_case,
        })
        .collect();
    if let Some(other_case) = requires_bundler(key, unit) {
        if found.iter().all(|folder| folder.other_case) {
            found.push(CasedValue {
                value: moved.unwrap_or_else(|| Arg::Known(".".to_string())),
                other_case,
            });
        }
    }
    found
}

/// Returns the folder of the project `uv` builds.
///
/// It is the one `--project` or `--directory` names, or the one it runs in for
/// `uv run`.
fn uv_project_folder(key: &str, unit: &Unit) -> Vec<CasedValue> {
    let args = unit.args.as_slice();
    let Some((_, program)) = located(key, args) else {
        return Vec::new();
    };
    let own = args
        .get(..program.unwrap_or(args.len()))
        .unwrap_or_default();
    // `uv run` builds the project of the folder it runs in; `uv tool
    // run` runs a tool of its own.
    let runs = locate(
        args,
        &[(RunnerOptions::List(&[]), &["run"])],
        RunnerOptions::List(UV_VALUES),
    )
    .or_else(|| uv_run(args))
    .is_some();
    let directory = folder_option(
        own,
        &["--directory"],
        ShortValue::NextWord,
        value_words(UV_VALUES),
    );
    let project = folder_option(
        own,
        &["--project"],
        ShortValue::NextWord,
        value_words(UV_VALUES),
    );
    let folder = match (directory, project) {
        (Some(directory), Some(project)) => {
            Some(crate::path::within(Some(&directory), &project, unit.shell))
        }
        (directory, project) => project
            .or(directory)
            .or_else(|| runs.then(|| Arg::Known(".".to_string()))),
    };
    folder.map(same_case).into_iter().collect()
}

/// Returns `folder`, found from a name written in the case looked for.
fn same_case(folder: Arg) -> CasedValue {
    CasedValue {
        value: folder,
        other_case: false,
    }
}
