//! Shells and interpreters given a script, inline code, or their input.
//!
//! This file tells which program is which. It also reads perl's in-place edits,
//! as `sed -i` is read.

use super::commands::is_stdin;
use super::option_readers::{after_options, after_options_by, join, WrapperWord};
use super::wrappers::{runner, runner_in, running, running_package, DELETERS};
use crate::inline_code;
use crate::launch::Launch;
use crate::unit::{Arg, InputReader};
use crate::Shell;

mod clusters;
mod fish_code;
mod javascript;
mod names;
mod option_lists;
mod options;
mod perl;
mod rake;
mod ruby_tools;
mod shells;

use clusters::bash_long;
pub(crate) use clusters::{cluster, long_option};
pub(in crate::launch) use fish_code::UNREAD_FISH;
use fish_code::{fish, fish_option, fish_valued};
pub(crate) use fish_code::{fish_codes, FishCodes};
use javascript::fetched;
pub(crate) use javascript::{after_run, BUN_VALUES, DENO_VALUES};
pub(super) use javascript::{bun, deno, reads_input};
use names::py_lists;
pub(crate) use names::{
    is_gem, is_interpreter, is_ipython, is_irb, is_jruby, is_node, is_py_launcher, is_python,
    is_ruby, is_shell, is_ts_node, loads_ruby_libraries, own_args, py_picks_three, ShellFamily,
};
pub(crate) use option_lists::{
    has_shell_syntax, java_loads, option_loads, rubyopt_loads, spec_loads, testopts_loads, Load,
};
use options::{bundle_has_code, RUNS_GIVEN};
pub(crate) use options::{code_options, options, ruby_tail, valued_options, InterpreterOptions};
pub(crate) use perl::perl_edits;
pub(crate) use rake::{
    loads_rake_project, rails_or_rake, rails_rc, rake_arguments, rake_options, runs_rake,
    runs_template, template_from, RubyTask,
};
pub(super) use rake::{rails, rake};
use ruby_tools::ruby_script;
pub(crate) use ruby_tools::{pattern_places, tool_loads};
use shells::generic_script;
pub(crate) use shells::{dashed_options, single_dash, Dashed};
pub(in crate::launch) use shells::{shell, trap, trap_inherited};

/// Whether an interpreter is handed an input.
///
/// The input is something piped into it, or a file redirected onto it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::launch) enum InterpreterInput {
    /// It is handed one.
    Handed,
    /// It is not.
    Nothing,
}

impl InterpreterInput {
    /// Returns `Handed` when `handed`.
    pub(in crate::launch) fn of(handed: bool) -> Self {
        if handed {
            Self::Handed
        } else {
            Self::Nothing
        }
    }
}

/// Returns what an interpreter runs: code the guard does not read, when given inline.
///
/// It also does when it reads code from its input. A script file or a
/// module is its own business. The flags that carry inline code differ per
/// interpreter. So a bundle (`-le`, `-Sc`) is read letter by letter: `-E` is
/// code for perl but an encoding for ruby. Where the script is, is read with
/// the interpreter's own table of the options that take a value
/// ([`options`]). `perl -I lib` has no script, so it reads its input.
///
/// `shell` is the line's. `input` is whether the interpreter is handed an
/// input: something piped into it, a file redirected onto it. A line with
/// nothing to run always reads its input under a shell that is not cmd.
/// Under cmd it does only when it is handed one.
pub(super) fn interpreter(
    key: &str,
    args: &[Arg],
    shell: Shell,
    input: InterpreterInput,
) -> Launch {
    let console = shell != Shell::Cmd || input == InterpreterInput::Handed;
    // `py -0` lists the Pythons it knows; `py -3 …` runs Python 3 with the
    // rest.
    if is_py_launcher(key) && py_lists(args) {
        return Launch::Itself;
    }
    let args = own_args(key, args);
    let read = options(key, args);
    if let Some(launch) = ruby_searched(key, args, &read) {
        return launch;
    }
    let code = takes_code(key, args, &read);
    let file = read.script.is_some() || read.module.is_some();
    let stdin = args.iter().any(|arg| arg.known().is_some_and(is_stdin));
    // Inline Python, JavaScript, Ruby and Perl are read, not left to the caller.
    if let (Some(language), Some(source)) =
        (inline_code::language(key), inline_code::code(key, args))
    {
        return Launch::Inline(language, source);
    }
    // `perl -pi -e 's/a/b/' FILE` is an in-place edit like `sed -i`: its
    // files are judged as writes instead.
    if key == "perl" && perl_edits(args).is_some() {
        return Launch::Itself;
    }
    // `python3 --version` prints and exits: it reads no input.
    if !code && !stdin && !file && inline_code::prints(key, args) {
        return Launch::Itself;
    }
    if code || stdin {
        return Launch::Reads(InputReader::Interpreter);
    }
    if let Some(launch) = module_or_script_unread(args, &read, input) {
        return launch;
    }
    // Nothing to run reads the input (the REPL) where there is one to read,
    // and so does `-i` once the script has run.
    if (!file || read.interactive) && console {
        Launch::Reads(InputReader::Interpreter)
    } else {
        Launch::Itself
    }
}

/// Returns what `ruby -S NAME …` runs, when `read`, the options of `args`, has `-S`.
///
/// It runs the program NAME of `PATH` with the rest. A name that is a path (`-S
/// ~/x.rb`, `-S /dev/stdin`) is run as the file it names, as `ruby PATH` runs
/// it. Such a file is judged as a script, and the answer is `None`.
fn ruby_searched(key: &str, args: &[Arg], read: &InterpreterOptions) -> Option<Launch> {
    if !read.searches {
        return None;
    }
    let at = read.script.filter(|_| is_ruby(key))?;
    // A name that starts with a dash is no program of `PATH`.
    if args[at].known().is_some_and(|name| name.starts_with('-')) {
        return Some(Launch::Reads(InputReader::Interpreter));
    }
    let plain = args[at].known().is_some_and(|name| {
        name != "-" && !name.contains(['/', '\\']) && crate::path::drive_of(name).is_none()
    });
    if !plain {
        return None;
    }
    // Options that load code or move it are not read.
    if read.loads {
        Some(Launch::Reads(InputReader::Interpreter))
    } else {
        Some(Launch::Runs(at))
    }
}

/// Whether the interpreter `key` is given code to run by its options.
///
/// The options are in `args`, and `read` read them.
fn takes_code(key: &str, args: &[Arg], read: &InterpreterOptions) -> bool {
    let (short, long) = code_options(key);
    // CPython's words after the script or the module are its own arguments,
    // not the interpreter's: `python3 -m zipfile -c a.zip src` makes an
    // archive. Its table names every option that takes a value, and it
    // refuses one it does not know. Not so for the others that read python's
    // options. IPython reads its own options after the file (`-c` there runs
    // code). PyPy has long options the table does not know that take a value
    // (`--jit off`). So every word of theirs is read.
    let cpython = key.starts_with("python") || is_py_launcher(key);
    let end = read
        .script
        .or(read.module.as_ref().map(|(_, own)| *own))
        .filter(|_| cpython && !read.unsure)
        .unwrap_or(args.len());
    let code = args.get(..end).unwrap_or(args).iter().any(|arg| {
        arg.known()
            .is_some_and(|text| match text.strip_prefix('-') {
                Some(bundle) if !bundle.is_empty() && !bundle.starts_with('-') => {
                    // A letter that takes the rest of the word as its value
                    // (`-Itest`, `-rbenchmark`) ends the bundle.
                    bundle_has_code(key, bundle, short)
                }
                _ => long.contains(&text),
            })
    });
    // Code in a `data:` URL that node loads first runs, and is not read.
    // `ipython --InteractiveShellApp.exec_lines=… x.py` runs code first.
    code || (is_node(key) && inline_code::loads_foreign_code(args)) || read.runs_code
}

/// Returns what the module or script `read` names in `args` makes the interpreter read.
///
/// It is given when that is not its file alone. `input` tells whether the
/// interpreter is handed an input.
fn module_or_script_unread(
    args: &[Arg],
    read: &InterpreterOptions,
    input: InterpreterInput,
) -> Option<Launch> {
    // `python3 -m timeit CODE` runs the code it is given, and `-m pdb` what it
    // reads. A dynamic module may be any.
    if let Some((module, _)) = &read.module {
        match module.known() {
            Some(name) if RUNS_GIVEN.contains(&name) => {
                return Some(Launch::Reads(InputReader::Interpreter))
            }
            Some(_) => {}
            None => return Some(Launch::Unread(module.clone())),
        }
    }
    let script = &args[read.script?];
    // `python3 "$F"`, `python3 <(curl …)`: a dynamic script, or a download.
    // What `xargs` passes on is the files a listing names.
    if script.known().is_none() && *script != Arg::Input {
        return Some(Launch::Unread(script.clone()));
    }
    // `node --stack-size 100 <<'JS'`: an option node passes to V8 may take
    // the word, and node its code from the input.
    (read.unsure && input == InterpreterInput::Handed)
        .then_some(Launch::Reads(InputReader::Interpreter))
}
