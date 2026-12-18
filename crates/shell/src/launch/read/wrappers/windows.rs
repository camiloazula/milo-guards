//! The Windows wrappers.
//!
//! They are `cmd /c`, `powershell -Command`, `Start-Process` and cmd's `start`.

use super::{in_folder, is_stdin, join, Launch};
use crate::located::Source;
use crate::powershell::{native, Params};
use crate::unit::{Arg, InputReader, Unit};
use crate::{unit, Shell};
use std::rc::Rc;

/// Returns what `cmd` runs.
///
/// `cmd /c …` or `cmd /k …` runs the rest of the line in cmd. Without either,
/// cmd reads commands from its input. A line that is not cmd's hands cmd its
/// words as one command line (see [`command_line`]). cmd reads it by its own
/// rules.
pub(crate) fn cmd(args: &[Arg], shell: Shell) -> Launch {
    // MSYS2 and Git Bash hand a word that starts with `//` to a Windows program
    // with one `/` off. So a POSIX line writes cmd's switches that way (`cmd
    // //c "rd /s /q x"`, `cmd //c del //q x`).
    let unescaped: Vec<Arg>;
    let args = if shell == Shell::Posix {
        unescaped = args
            .iter()
            .map(
                |arg| match arg.known().and_then(|text| text.strip_prefix('/')) {
                    Some(rest) if rest.starts_with('/') => Arg::Known(rest.to_string()),
                    _ => arg.clone(),
                },
            )
            .collect();
        unescaped.as_slice()
    } else {
        args
    };
    let line;
    let args = if shell == Shell::Cmd {
        args
    } else {
        line = command_line(args, shell);
        line.as_slice()
    };
    for (at, arg) in args.iter().enumerate() {
        let Some(text) = arg.known() else { continue };
        let lower = text.to_ascii_lowercase();
        if lower == "/c" || lower == "/k" || lower == "/r" {
            return Launch::Script(
                Shell::Cmd,
                join(&args[at + 1..]),
                Source::joined(&args[at + 1..]),
            );
        }
        if let Some(rest) = ["/c", "/k", "/r"]
            .iter()
            .find_map(|switch| lower.strip_prefix(switch))
        {
            if !rest.starts_with(' ') && !rest.is_empty() && !rest.starts_with(':') {
                let mut script = vec![Arg::Known(text[2..].to_string())];
                script.extend(args[at + 1..].iter().cloned());
                return Launch::Script(Shell::Cmd, join(&script), Source::NONE);
            }
        }
    }
    if unit::plain(args).is_empty() {
        Launch::Reads(InputReader::Shell)
    } else {
        Launch::Itself
    }
}

/// Returns `args` as `cmd` reads them when a PowerShell or POSIX line starts
/// it.
///
/// The shell builds one command line, putting a word that holds white space in
/// double quotes. Then cmd splits it again, keeping the quotes, by its own rule
/// for the quotes around the command after `/c` (see [`native::words`]). So
/// `cmd /c bash -c "rm -rf ~"` runs `bash -c "rm -rf ~"` from any shell, not
/// `bash -c rm -rf ~`.
///
/// - PowerShell quotes a word with white space outside the quotes it holds,
///   and leaves those as they are. It does so for `cmd.exe` in every mode of
///   passing arguments.
/// - A POSIX shell on Windows (Cygwin, MSYS2) quotes one with white space or
///   a quote. It puts `\` before each quote in it, as the C runtime reads
///   them.
///
/// A dynamic word stays one, where it stands.
pub(super) fn command_line(args: &[Arg], shell: Shell) -> Vec<Arg> {
    let mut words = Vec::new();
    let mut line: Vec<String> = Vec::new();
    for arg in args {
        if let Some(text) = arg.known() {
            line.push(quoted_for_cmd(text, shell));
            continue;
        }
        let split = native::words("cmd", &words, &line.join(" "));
        words.extend(split.into_iter().map(Arg::Known));
        line.clear();
        words.push(arg.clone());
    }
    let split = native::words("cmd", &words, &line.join(" "));
    words.extend(split.into_iter().map(Arg::Known));
    words
}

/// Returns `word` as `shell` writes it on the command line it hands `cmd` (see
/// [`command_line`]).
pub(super) fn quoted_for_cmd(word: &str, shell: Shell) -> String {
    let powershell = shell == Shell::PowerShell;
    let mut inside = false;
    let quote = word.is_empty()
        || word.chars().any(|c| {
            if c == '"' {
                inside = !inside;
                !powershell
            } else {
                c.is_whitespace() && !(powershell && inside)
            }
        });
    if !quote {
        return word.to_string();
    }
    if powershell {
        return format!("\"{word}\"");
    }
    // The C runtime's escapes: the backslashes before a quote doubled and
    // one more for the quote, and those at the end doubled before the
    // closing quote.
    let mut text = String::with_capacity(word.len() + 2);
    text.push('"');
    let mut backslashes = 0;
    for c in word.chars() {
        if c == '"' {
            text.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        text.push(c);
    }
    text.extend(std::iter::repeat_n('\\', backslashes));
    text.push('"');
    text
}

/// Reads what `powershell` and `pwsh` run.
///
/// - `-Command`, or in Windows PowerShell a first argument that is not a
///   parameter, runs the rest.
/// - `-EncodedCommand` runs what cannot be read.
/// - `-File` runs a script file.
/// - With none of them, it reads commands from its input.
///
/// `-WorkingDirectory` (`-wd`) starts the script in a folder of its own.
pub(crate) fn powershell(args: &[Arg]) -> Launch {
    let (entry, folder) = powershell_entry(args);
    match entry {
        PowerShellEntry::Launch(launch @ Launch::Script(..)) => in_folder(folder, launch),
        PowerShellEntry::Launch(launch) => launch,
        PowerShellEntry::File(_) => Launch::Itself,
        PowerShellEntry::Rest { words: rest, .. } => in_folder(
            folder,
            Launch::Script(Shell::PowerShell, join(rest), Source::joined(rest)),
        ),
    }
}

/// Returns the script file `powershell` or `pwsh` runs from its arguments.
///
/// It is the one `-File` names, or the first word that is not a parameter. The
/// `pwsh` shell runs that word as a file, and Windows PowerShell runs it as a
/// command. It is `None` when it is not known now, or no file is run.
pub(crate) fn powershell_file(args: &[Arg]) -> Option<Arg> {
    match powershell_entry(args).0 {
        PowerShellEntry::File(file) => Some(file),
        PowerShellEntry::Rest {
            words: [first, ..],
            moved,
        } => first.known().map(|file| file_arg(file, moved)),
        PowerShellEntry::Launch(_) | PowerShellEntry::Rest { .. } => None,
    }
}

/// How `powershell` and `pwsh` start, before it is a [`Launch`].
pub(super) enum PowerShellEntry<'a> {
    /// What the arguments make it do.
    Launch(Launch),
    /// Marks `-File name`, with the name known now, which runs that script
    /// file.
    File(Arg),
    /// A first word that is not a parameter, with the words after it.
    ///
    /// They are run as a command.
    Rest {
        /// The first word and the words after it.
        words: &'a [Arg],
        /// Whether `-WorkingDirectory` moved the folder a file is read from.
        moved: bool,
    },
}

/// Returns the [`PowerShellEntry`] of `args`, and the folder
/// `-WorkingDirectory` (`-wd`) names.
///
/// The folder is the last one given before the entry.
pub(super) fn powershell_entry(args: &[Arg]) -> (PowerShellEntry<'_>, Option<Arg>) {
    let mut folder = None;
    let entry = powershell_entry_in(args, &mut folder);
    (entry, folder)
}

pub(super) fn powershell_entry_in<'a>(
    args: &'a [Arg],
    folder: &mut Option<Arg>,
) -> PowerShellEntry<'a> {
    let mut at = 0;
    // Whether `-WorkingDirectory` has moved the folder a file is read from.
    let mut moved = false;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            return PowerShellEntry::Rest {
                words: &args[at..],
                moved,
            };
        };
        // pwsh takes `--wd` as `-wd`: a second dash after the first is
        // dropped before the name is matched.
        let Some(name) = text
            .strip_prefix('-')
            .map(|name| name.strip_prefix('-').unwrap_or(name))
            .or_else(|| text.strip_prefix('/'))
        else {
            return PowerShellEntry::Rest {
                words: &args[at..],
                moved,
            };
        };
        // `-File:name`: the value joined to the parameter.
        if let Some((param, value)) = name.split_once(':') {
            let param = param.to_ascii_lowercase();
            if !value.is_empty() && !param.is_empty() && "file".starts_with(&param) {
                return PowerShellEntry::File(file_arg(value, moved));
            }
            // `-wd:DIR`, `-wo:DIR`.
            if !value.is_empty() && working_directory(&param) {
                *folder = Some(Arg::Known(value.to_string()));
                moved = true;
                at += 1;
                continue;
            }
        }
        let name = name.trim_end_matches(':').to_ascii_lowercase();
        match parameter(args, at, &name, moved) {
            ParameterAction::Skip(taken) => at += taken,
            ParameterAction::Folder(named) => {
                moved = true;
                *folder = named;
                at += 2;
            }
            ParameterAction::Entry(entry) => return entry,
        }
    }
    PowerShellEntry::Launch(Launch::Reads(InputReader::Shell))
}

/// What [`powershell_entry_in`] does with one of PowerShell's parameters.
enum ParameterAction<'a> {
    /// Skip this many words, the parameter's and its value's.
    Skip(usize),
    /// Marks `-WorkingDirectory` with the folder it names, which is skipped
    /// with its value.
    Folder(Option<Arg>),
    /// The parameter tells what PowerShell runs.
    Entry(PowerShellEntry<'a>),
}

/// Reads the parameter `name` at `at` in `args`.
///
/// `name` is in lower case, with its dashes off. `moved` tells whether
/// `-WorkingDirectory` has moved the folder a file is read from.
fn parameter<'a>(args: &'a [Arg], at: usize, name: &str, moved: bool) -> ParameterAction<'a> {
    if name.is_empty() {
        return ParameterAction::Entry(PowerShellEntry::Launch(Launch::Reads(InputReader::Shell)));
    }
    if matches!(name, "help" | "h" | "?") {
        return ParameterAction::Entry(PowerShellEntry::Launch(Launch::Itself));
    }
    // `-Version 2` picks the engine and the command after it still runs;
    // `-Version` alone prints the version.
    if name == "v" || (name.len() >= 2 && "version".starts_with(name)) {
        let value = args
            .get(at + 1)
            .and_then(Arg::known)
            .is_some_and(|next| !next.starts_with(['-', '/']));
        return if value {
            ParameterAction::Skip(2)
        } else {
            ParameterAction::Entry(PowerShellEntry::Launch(Launch::Itself))
        };
    }
    if matches!(name, "ex" | "ep") || (name.len() >= 3 && "executionpolicy".starts_with(name)) {
        ParameterAction::Skip(2)
    } else if name == "e" || name == "ec" || (name.len() >= 2 && "encodedcommand".starts_with(name))
    {
        ParameterAction::Entry(PowerShellEntry::Launch(Launch::Encoded))
    } else if "command".starts_with(name) {
        ParameterAction::Entry(command_entry(&args[at + 1..]))
    } else if "file".starts_with(name) {
        ParameterAction::Entry(file_entry(args.get(at + 1), moved))
    } else if working_directory(name) {
        ParameterAction::Folder(args.get(at + 1).cloned())
    } else if takes_a_value(name) {
        ParameterAction::Skip(2)
    } else {
        ParameterAction::Skip(1)
    }
}

/// Returns what PowerShell runs for `-Command` and the words `rest` after it.
fn command_entry(rest: &[Arg]) -> PowerShellEntry<'_> {
    PowerShellEntry::Launch(match rest {
        [] => Launch::Itself,
        [only] if only.known() == Some("-") => Launch::Reads(InputReader::Shell),
        rest => Launch::Script(Shell::PowerShell, join(rest), Source::joined(rest)),
    })
}

/// Returns what PowerShell runs for `-File` and the word `next` after it.
///
/// `moved` says `-WorkingDirectory` moved the folder the file is read from.
fn file_entry<'a>(next: Option<&Arg>, moved: bool) -> PowerShellEntry<'a> {
    match next {
        Some(Arg::Known(stdin)) if is_stdin(stdin) => {
            PowerShellEntry::Launch(Launch::Reads(InputReader::Shell))
        }
        Some(Arg::Known(file)) => PowerShellEntry::File(file_arg(file, moved)),
        None => PowerShellEntry::Launch(Launch::Itself),
        Some(script) => PowerShellEntry::Launch(Launch::Script(
            Shell::PowerShell,
            script.clone(),
            Source::arg(script),
        )),
    }
}

/// Whether PowerShell's parameter `name` (in lower case) takes the next word.
///
/// It takes it as its value. `-WorkingDirectory` is apart.
fn takes_a_value(name: &str) -> bool {
    matches!(
        name,
        "windowstyle"
            | "w"
            | "win"
            | "configurationname"
            | "outputformat"
            | "of"
            | "o"
            | "inputformat"
            | "if"
            | "settingsfile"
            | "custompipename"
    )
}

/// Whether `name`, a `pwsh` or `powershell` parameter, is `-WorkingDirectory`.
///
/// `name` is in lower case. It matches `-wd`, or any prefix of it from `-wo`
/// on, as pwsh matches it.
pub(super) fn working_directory(name: &str) -> bool {
    name == "wd"
        || (name.len() >= 2 && name.starts_with("wo") && "workingdirectory".starts_with(name))
}

/// Returns the script `file` names.
///
/// After `-WorkingDirectory` it is read from a folder the line gives, so it is
/// dynamic.
pub(super) fn file_arg(file: &str, moved: bool) -> Arg {
    if moved {
        Arg::Unknown(file.to_string())
    } else {
        Arg::Known(file.to_string())
    }
}

/// Reads `Start-Process` by its parameters.
///
/// - the program in `-FilePath`, or its aliases `-Path` and `-PSPath`, or first
/// - its arguments in `-ArgumentList`, or after it, split again by the program
///   (see [`native::words`])
/// - `-Verb RunAs` to run it elevated
///
/// Every other parameter that takes a value takes it (`-WindowStyle Hidden`).
pub(crate) fn start_process(unit: &Unit) -> Launch {
    let params = Params::start_process(&unit.args);
    let mut positional = params.positional.iter();
    let program = params
        .values(&["filepath"])
        .first()
        .copied()
        .or_else(|| positional.next().copied());
    let Some(program) = program else {
        return Launch::Itself;
    };
    let given = params
        .values(&["argumentlist"])
        .into_iter()
        .chain(positional.copied());
    let args = program_args(program, given);
    let mut wrappers = unit.wrappers.clone();
    wrappers.push("start-process".to_string());
    if params.values(&["verb"]).iter().any(|verb| {
        verb.known()
            .is_some_and(|verb| verb.eq_ignore_ascii_case("runas"))
    }) {
        wrappers.push("runas".to_string());
    }
    // `-WorkingDirectory` starts the program in a folder of its own.
    let folder = params
        .values(&["workingdirectory"])
        .last()
        .map(|folder| (*folder).clone());
    let launch = Launch::Replace(Box::new(Unit {
        wrappers,
        // `-Environment @{ BASH_ENV = … }` is for the program it starts.
        startup: Rc::clone(&unit.startup),
        depth: unit.depth,
        names: unit.names.clone(),
        line_part: unit.line_part.clone(),
        // Its arguments are not the unit's.
        words: crate::located::Worded::default(),
        ..Unit::new(unit.shell, program.clone(), args, unit.stage)
    }));
    in_folder(folder, launch)
}

/// Returns the arguments `Start-Process` hands `program`, from the words it is
/// `given`.
///
/// The arguments are joined into one command line, which the program
/// splits by its own rules: a run of strings known now is split as one.
fn program_args<'a>(program: &Arg, given: impl Iterator<Item = &'a Arg>) -> Vec<Arg> {
    let key = program
        .known()
        .map(|program| unit::key(program, Shell::PowerShell))
        .unwrap_or_default();
    let mut args = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    for arg in given {
        if let Arg::Known(text) = arg {
            line.push(text);
            continue;
        }
        let words = native::words(&key, &args, &line.join(" "));
        args.extend(words.into_iter().map(Arg::Known));
        line.clear();
        args.push(arg.clone());
    }
    let words = native::words(&key, &args, &line.join(" "));
    args.extend(words.into_iter().map(Arg::Known));
    args
}

/// Returns the file `Start-Process -RedirectStandardInput` feeds the program it starts.
///
/// It does so as `program < file` does. The parameter may be `-RSI`, or a start
/// of it no other parameter has.
pub(crate) fn standard_input(unit: &Unit) -> Option<Arg> {
    Params::start_process(&unit.args)
        .values(&["redirectstandardinput"])
        .first()
        .map(|file| (*file).clone())
}

/// Reads what cmd's `start` runs.
///
/// A quoted title comes first, then its `/` options, then the program. `/d DIR`
/// (also `/dDIR`) starts it in `DIR`.
pub(crate) fn start(args: &[Arg]) -> Launch {
    let mut folder = None;
    let mut at = 0;
    if args
        .first()
        .and_then(Arg::known)
        .is_some_and(|title| title.is_empty() || title.contains(char::is_whitespace))
    {
        at = 1;
    }
    while let Some(arg) = args.get(at) {
        match arg.known().map(str::to_ascii_lowercase) {
            Some(text) if text == "/d" => {
                folder = args.get(at + 1).cloned();
                at += 2;
            }
            Some(text) if matches!(text.as_str(), "/affinity" | "/node") => at += 2,
            Some(text) if text.starts_with("/d") => {
                folder = arg.known().map(|text| Arg::Known(text[2..].to_string()));
                at += 1;
            }
            Some(text) if text.starts_with('/') => at += 1,
            _ => return in_folder(folder, Launch::Runs(at)),
        }
    }
    Launch::Itself
}
