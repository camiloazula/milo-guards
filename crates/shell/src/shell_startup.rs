//! Shell variables whose value a shell runs later.
//!
//! The variables are:
//! - `PS4`, expanded with command substitution each time `set -x` prints a
//!   trace line;
//! - `PS0`, `PS1` and `PS2`, the prompts, expanded the same way each time an
//!   interactive bash prints one;
//! - `PROMPT_COMMAND`, a script an interactive bash runs before each prompt;
//! - `BASH_ENV`, expanded the same way, then run as a script by every
//!   non-interactive bash.
//!
//! An assignment is read where it is written:
//! - a value with code in it is a script that runs later;
//! - a dynamic value is a script nobody can read;
//! - a `BASH_ENV` file is a script the shell it is handed to runs.
//!
//! `ENV` names a file an interactive POSIX `sh` runs the same way. So it is
//! read only as the file it names.

use std::borrow::Cow;
use std::rc::Rc;

use crate::programs::zip_env_options::Names;
use crate::unit::{self, ActionCopied, Arg, Dir, RunsIn, Split};
use crate::{Rule, Shell};

/// The variables read here.
pub(crate) const VARIABLES: [&str; 6] = ["PS0", "PS1", "PS2", "PS4", PROMPT_COMMAND, "BASH_ENV"];

/// The variable whose value is a script, not a prompt.
///
/// Bash runs it before it prints each prompt, and every element of it when it
/// is an array.
const PROMPT_COMMAND: &str = "PROMPT_COMMAND";

/// How many different `BASH_ENV` files a line may set and still be judged.
///
/// Each shell is judged against each file. Past this count the line is
/// `unknown`.
const MOST: usize = 16;

/// The most digits a subscript may have to be read as its number.
///
/// Eighteen digits are below 2^63, so they cannot wrap.
const MOST_DIGITS: usize = 18;

/// The POSIX special builtins.
///
/// An assignment in front of one stays set after it. It is exported in POSIX
/// mode, and for the `EXIT` and `RETURN` traps bash runs after it.
pub(crate) const SPECIAL: [&str; 15] = [
    ":", ".", "break", "continue", "eval", "exec", "exit", "export", "readonly", "return", "set",
    "shift", "times", "trap", "unset",
];

/// The variable that names a file an interactive POSIX `sh` runs first.
///
/// The `sh` runs it before it reads its commands. Such an `sh` is dash, ksh and
/// others like them, and bash only when it is `sh`. Every other program leaves
/// it be. It is a name many programs give their own setting (`ENV=production`).
pub(crate) const SH_ENV: &str = "ENV";

/// The shells that run the file [`SH_ENV`] names.
pub(crate) const SH_SHELLS: [&str; 10] = [
    "sh", "dash", "ash", "ksh", "ksh93", "mksh", "pdksh", "oksh", "yash", "posh",
];

/// A file `BASH_ENV` or `ENV` names, and where it was named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Startup {
    /// The file, or a dynamic value that names it.
    pub(crate) file: Arg,
    /// Whether `ENV` names it, which only the shells of [`SH_SHELLS`] run.
    pub(crate) sh_only: bool,
    /// Whether the name went through an expansion (`$PWD/e.sh`).
    ///
    /// Then the shell that assigned it resolved it where the assignment ran.
    /// That place is not where the shell that runs the file is. A name written
    /// out is the child's to resolve.
    pub(crate) expanded: bool,
    /// The folder the line had moved to when it was assigned.
    pub(crate) assigned: Dir,
}

/// Adds `entry` to `list` unless it is there already.
///
/// It returns `false` when the list is full, so the line has more files than
/// are read.
pub(crate) fn push(list: &mut Rc<Vec<Startup>>, entry: Startup) -> bool {
    if list.contains(&entry) {
        return true;
    }
    if list.len() >= MOST {
        return false;
    }
    Rc::make_mut(list).push(entry);
    true
}

/// Variables whose value is a number, a place or a name the shell sets itself.
///
/// In a `PS4` they are text, not code (`"+ $LINENO: "`).
const PLAIN: [&str; 11] = [
    "LINENO",
    "BASH_SOURCE",
    "BASH_LINENO",
    "FUNCNAME",
    "SECONDS",
    "RANDOM",
    "EPOCHSECONDS",
    "EPOCHREALTIME",
    "SHLVL",
    "PPID",
    "BASHPID",
];

/// Places the shell sets, plain text until the line sets them.
///
/// They are `HOME` and `TMPDIR`, when the line does not assign them. The
/// variable `PWD` is one too, while the line has not moved to a name that may
/// hold code (see [`Split::pwd_is_plain`]).
const PLACES: [&str; 3] = ["HOME", "PWD", "TMPDIR"];

/// Returns the variable an assignment to `name` sets, when it is one of [`VARIABLES`].
///
/// `PS4[0]` is `PS4`. So is any subscript that may be the first element,
/// which is the variable's value (`PS4[i]`, `PS4[$n]`). Only a number other
/// than zero is another element.
pub(crate) fn variable(name: &str) -> &str {
    let Some((base, rest)) = name.split_once('[') else {
        return name;
    };
    // Each element of `PROMPT_COMMAND` runs.
    if base == PROMPT_COMMAND {
        return base;
    }
    match rest.strip_suffix(']') {
        Some(index)
            if !index.is_empty()
                && index.len() <= MOST_DIGITS
                && index.chars().all(|c| c.is_ascii_digit())
                && index.chars().any(|c| c != '0') =>
        {
            name
        }
        Some(_) => base,
        None => name,
    }
}

/// Whether `text`, a value the shell expands, holds code it runs.
///
/// Such code is `$(…)`, a backtick, or a funsub (`${ cmd; }`, `${| cmd; }`),
/// which bash 5.3 runs as a command.
pub(crate) fn runs(text: &str) -> bool {
    text.contains("$(")
        || text.contains('`')
        || text
            .match_indices("${")
            .any(|(at, _)| matches!(text[at + 2..].chars().next(), Some(' ' | '\t' | '\n' | '|')))
}

/// A prompt as bash prints it.
///
/// It holds the text, and whether it holds an escape the guard cannot decode.
pub(crate) struct Prompt<'a> {
    pub(crate) text: Cow<'a, str>,
    /// An escape whose output is dynamic, left as written.
    ///
    /// An example is `\D{fmt}`, which is `strftime`'s output when the prompt
    /// prints.
    pub(crate) undecoded: bool,
}

/// Reads `text` as bash prints a prompt from it.
///
/// This comes before the expansion that finds `$(`.
///
/// The escapes are read so:
/// - `\N`, `\NN` and `\NNN`, one to three octal digits, are the character
///   with that code (`\0` is nothing).
/// - `\[` and `\]` are nothing. Bash prints them as readline's markers, or
///   as nothing without line editing. Nothing is the reading that finds
///   code.
/// - `\$` is read as `$` (`#` for root, which holds no code).
/// - `\\` is a backslash, which ends no escape.
/// - `\D{fmt}` is the output of `strftime`, which may be any text. It is
///   left as written and reported.
/// - any other escape prints a name or a number, never a `$`, `(` or
///   backtick. It is left as written.
///
/// Bash 3.2, the `/bin/bash` of a Mac, decodes only three-digit escapes
/// (`\44(` prints as written). Newer bash reads one to three digits. The
/// code is found under the reading that decodes more, which holds the code
/// of the other too.
///
/// Bash 3.2 keeps `\$` as an escaped `$` that starts no code by itself
/// (`PS4='\$(rm -rf ~)'` runs nothing there). Other versions are not known
/// to. So a `$(` after it is read as code: the safe side. What the `$` joins
/// with is [`quote`]'s to settle (`\$$(rm -rf ~)` runs the `$(`).
pub(crate) fn prompt(text: &str) -> Prompt<'_> {
    if !text.contains('\\') {
        return Prompt {
            text: Cow::Borrowed(text),
            undecoded: false,
        };
    }
    let mut decoded = String::with_capacity(text.len());
    let mut undecoded = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            decoded.push(c);
            continue;
        }
        let digits: Vec<u32> = chars
            .clone()
            .take(3)
            .map_while(|digit| digit.to_digit(8))
            .collect();
        if !digits.is_empty() {
            let code = digits.iter().fold(0, |code, digit| code * 8 + digit);
            // `\0` is the NUL character, which a prompt drops.
            if code & 0xff != 0 {
                decoded.push(char::from(u8::try_from(code & 0xff).unwrap_or(b'?')));
            }
            chars.nth(digits.len() - 1);
            continue;
        }
        match chars.clone().next() {
            Some('[' | ']') => {
                chars.next();
            }
            Some('$') => {
                chars.next();
                decoded.push('$');
            }
            Some(next) => {
                undecoded |= next == 'D' && chars.as_str().starts_with("D{");
                decoded.push(c);
                decoded.push(next);
                chars.next();
            }
            None => decoded.push(c),
        }
    }
    Prompt {
        text: Cow::Owned(decoded),
        undecoded,
    }
}

/// How an assignment was written.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AssignmentForm {
    /// Whether the name was written with an expansion in it.
    pub(crate) expanded: bool,
    /// Whether the value may hold `$PWD`.
    ///
    /// Such a value is judged against every `cd` of the line, wherever it sits
    /// (see `Split::note_pwd_used`).
    pub(crate) pwd: bool,
}

/// Whether an assignment to `name` is read here: one of [`VARIABLES`], or
/// [`SH_ENV`].
pub(crate) fn read_here(name: &str) -> bool {
    VARIABLES.contains(&name) || name == SH_ENV || function_variable(name, Names::Exact)
}

/// The start of a variable name that holds a function for bash to import.
///
/// The variable `BASH_FUNC_name%%` holds `() { body }`. Every bash that
/// starts with it in its environment defines that as the function `name`.
/// No part of the line that starts it shows the body.
const FUNCTIONS: &str = "BASH_FUNC_";

/// What the name of one starts with in the bash 3.2 of macOS:
/// `__BASH_FUNC<name>()`.
const MAC_FUNCTIONS: &str = "__BASH_FUNC<";

/// Whether the variable `name` holds a function for a bash to import.
///
/// Its name starts with [`FUNCTIONS`] or [`MAC_FUNCTIONS`], compared as
/// `names` says: Windows reads the names of variables in any case.
pub(crate) fn function_variable(name: &str, names: Names) -> bool {
    [FUNCTIONS, MAC_FUNCTIONS].iter().any(|prefix| {
        name.get(..prefix.len()).is_some_and(|head| {
            if names == Names::Folded {
                head.eq_ignore_ascii_case(prefix)
            } else {
                head == *prefix
            }
        })
    })
}

/// Returns the function a variable of [`function_variable`] defines.
///
/// The name must be a shape bash imports, and the function's name a plain
/// one. The shapes are `BASH_FUNC_name%%`, `BASH_FUNC_name()` (older bash)
/// and `__BASH_FUNC<name>()`.
fn function_name(name: &str, names: Names) -> Option<&str> {
    let after = |prefix: &str| {
        name.get(..prefix.len())
            .filter(|head| {
                if names == Names::Folded {
                    head.eq_ignore_ascii_case(prefix)
                } else {
                    head == &prefix
                }
            })
            .and_then(|_| name.get(prefix.len()..))
    };
    let function = after(FUNCTIONS)
        .and_then(|rest| rest.strip_suffix("%%").or_else(|| rest.strip_suffix("()")))
        .or_else(|| after(MAC_FUNCTIONS).and_then(|rest| rest.strip_suffix(">()")))?;
    (function
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && function
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then_some(function)
}

/// Whether `name`, in any case, names a file a shell runs first: `BASH_ENV`
/// or [`SH_ENV`].
pub(crate) fn named_file(name: &str) -> bool {
    name.eq_ignore_ascii_case("BASH_ENV") || name.eq_ignore_ascii_case(SH_ENV)
}

/// Notes `value`, given to the variable `name`, when it names a startup file.
///
/// A startup file is one that a shell the line starts runs (see [`entry`]).
///
/// The value is given by PowerShell (`$env:BASH_ENV = …`, `Set-Item
/// Env:BASH_ENV …`, .NET) or by cmd (`set BASH_ENV=…`).
pub(crate) fn environment(split: &mut Split, name: Option<&str>, value: Arg, depth: usize) {
    if let Some(name) = name.filter(|name| function_variable(name, Names::Folded)) {
        function(split, name, &value, depth, Names::Folded);
        return;
    }
    if let Some(entry) = entry(split, name, value) {
        split.add_startup(entry);
    }
}

/// Returns the file `value` names for a shell.
///
/// The `value` is given to the variable `name` in PowerShell or cmd.
///
/// This is when the variable names a file that a shell the line starts
/// runs. The name may be in any case, as on Windows. The file's code is not
/// read: the shell it is handed to runs the file, which the line does not
/// show. For a name that may be any variable, it is taken for `BASH_ENV`. An
/// empty value and `$null` remove the variable, and name no file.
pub(crate) fn entry(split: &Split, name: Option<&str>, value: Arg) -> Option<Startup> {
    let sh_only = match name {
        None => false,
        Some(name) if name.eq_ignore_ascii_case("BASH_ENV") => false,
        Some(name) if name.eq_ignore_ascii_case(SH_ENV) => true,
        Some(_) => return None,
    };
    if matches!(value, Arg::Null) || value.known().is_some_and(str::is_empty) {
        return None;
    }
    Some(Startup {
        file: value,
        sh_only,
        expanded: false,
        assigned: split.current_dir(),
    })
}

/// Reads the assignment `name=value`.
///
/// It gives the findings the assignment carries, and the file `BASH_ENV` or
/// `ENV` names when it names one.
pub(crate) fn read_assignment(
    split: &mut Split,
    name: &str,
    value: &Arg,
    depth: usize,
    written: AssignmentForm,
) -> Option<Startup> {
    // `CDPATH=x cd sub` moves to a folder the line made: `PWD` is its name.
    if name == "CDPATH" {
        split.reassign(name);
    }
    // `ENV=x.sh sh -c true`: the file, whatever its value, as only a shell
    // that reads it is judged by it.
    if name == SH_ENV {
        return (!value.known().is_some_and(str::is_empty)).then(|| Startup {
            file: value.clone(),
            sh_only: true,
            expanded: written.expanded,
            assigned: split.current_dir(),
        });
    }
    if function_variable(name, Names::Exact) {
        function(split, name, value, depth, Names::Exact);
        return None;
    }
    if !VARIABLES.contains(&name) {
        return None;
    }
    read_runs_later(split, name, value, depth, written)
}

/// Reads the assignment of `name`, one of the [`VARIABLES`].
///
/// A shell runs the value of such a variable later, or reads it as a startup
/// file.
fn read_runs_later(
    split: &mut Split,
    name: &str,
    value: &Arg,
    depth: usize,
    written: AssignmentForm,
) -> Option<Startup> {
    let AssignmentForm { expanded, pwd } = written;
    let bash_env = name == "BASH_ENV";
    let command = name == PROMPT_COMMAND;
    let read_as = if bash_env {
        ValueForm::StartupFile
    } else if command {
        ValueForm::Script
    } else {
        ValueForm::Prompt
    };
    let ValueText {
        prompt: Prompt { text, undecoded },
        runs_code: code,
    } = run_text(split, value, read_as, depth);
    // A `PS4` of text and the shell's own numbers is a prompt; any other
    // expansion can hold code, which the shell runs each time. A script
    // given an expansion is one the line does not show whole.
    // An escape the guard cannot decode may print the `$` of a `$(`, or the
    // `(` that follows one, so beside those characters it is not read.
    let unknown = if command {
        !matches!(value, Arg::Known(_))
    } else {
        value.is_unknown() && (bash_env || !plain(value, split))
            || undecoded && text.contains(['$', '(', '`'])
    };
    // The file `BASH_ENV` names goes through the same expansion.
    let named_by_expansion = bash_env && text.contains(['$', '`']);
    if unknown || named_by_expansion {
        split.problem(
            Rule::Unknown,
            "sets a variable the shell runs later to a value only known when it runs",
            Some(value.text()),
        );
    }
    if pwd && !unknown && !named_by_expansion {
        split.note_pwd_used(value.text());
    }
    match value {
        Arg::Known(file) if bash_env && !code && !file.is_empty() => Some(Startup {
            file: value.clone(),
            sh_only: false,
            expanded,
            assigned: split.current_dir(),
        }),
        _ => None,
    }
}

/// Names what a shell reads the value of one of the [`VARIABLES`] as.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueForm {
    /// Marks `BASH_ENV`, whose value names a startup file.
    StartupFile,
    /// Marks `PROMPT_COMMAND`, whose value is a script.
    Script,
    /// Marks any other, whose value is a prompt with its escapes decoded first.
    Prompt,
}

/// The text of a variable's value as the shell reads it, from [`run_text`].
struct ValueText<'v> {
    /// The text, with a prompt's escapes decoded.
    prompt: Prompt<'v>,
    /// Whether the value runs code, which is read as a script the line runs later.
    runs_code: bool,
}

/// Returns the text of a variable's `value` as the shell reads it.
///
/// It comes with whether the value runs code. That code is read as a script the
/// line runs later. The shell reads the value `read_as` says.
fn run_text<'v>(
    split: &mut Split,
    value: &'v Arg,
    read_as: ValueForm,
    depth: usize,
) -> ValueText<'v> {
    let bash_env = read_as == ValueForm::StartupFile;
    let command = read_as == ValueForm::Script;
    let text = match value {
        Arg::Known(text) | Arg::Template { text, .. } => text.as_str(),
        // An ANSI-C string holds its escapes undecoded, so it is not read.
        Arg::Unknown(_) | Arg::Input | Arg::Null => "",
    };
    // `PS4='\044(cmd)'`: the prompt's escapes are decoded first.
    let Prompt { text, undecoded } = if bash_env || command {
        Prompt {
            text: Cow::Borrowed(text),
            undecoded: false,
        }
    } else {
        prompt(text)
    };
    // A `PROMPT_COMMAND` is the script itself; a prompt holds code only where
    // it expands a command.
    let code = command || runs(&text);
    if command {
        later_script(split, &text, depth);
    } else if code {
        later(split, &text, depth);
    }
    ValueText {
        prompt: Prompt { text, undecoded },
        runs_code: code,
    }
}

/// Reads the function the variable `name` (`BASH_FUNC_f%%`) hands a bash.
///
/// The body is `value` (`() { … }`). It is read as the definition
/// `f() { … }` is. What follows its closing brace is read with it, since an
/// old bash runs that as the shell imports it.
///
/// A value or a name that is not that shape is dynamic. Examples are a name
/// bash does not import, and a dynamic body. A variable set to nothing (an
/// empty value, `$null`) holds no function. The name is compared as `names`
/// says.
pub(crate) fn function(split: &mut Split, name: &str, value: &Arg, depth: usize, names: Names) {
    if matches!(value, Arg::Null) || value.known().is_some_and(str::is_empty) {
        return;
    }
    match (function_name(name, names), value.known()) {
        (Some(function), Some(body)) if body.trim_start().starts_with("()") => {
            let definition = format!("{function}{}", body.trim_start());
            split.enter_branches(1);
            split.enter_bodies(1);
            let began = split.begin_later();
            unit::script_in(
                split,
                &definition,
                Shell::Posix,
                depth + 1,
                RunsIn::OwnProcess,
            );
            split.leave_branches(1);
            split.leave_bodies(1);
            split.end_later(began, ActionCopied::BySubshells);
        }
        _ => split.problem(
            Rule::Unknown,
            "sets a function a bash it starts runs, which the guard cannot read",
            Some(value.text()),
        ),
    }
}

/// Returns the assignments among the words of `env` (`env PS4=… cmd`): the files
/// `BASH_ENV` names.
pub(crate) fn env(split: &mut Split, words: &[Arg], depth: usize) -> Vec<Startup> {
    words
        .iter()
        .filter_map(word)
        // The words are values already, so the line can no longer say
        // whether `$PWD` was one of them: it is taken as if it was.
        .filter_map(|(name, value)| {
            read_assignment(
                split,
                &name,
                &value,
                depth,
                AssignmentForm {
                    expanded: false,
                    pwd: true,
                },
            )
        })
        .collect()
}

/// Returns the name and the value of `text`, an assignment.
///
/// The name ends at the first `=` outside a subscript (`a[i=1]=x`), without the
/// `+` of `+=`.
fn assignment(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => {
                let name = &text[..at];
                return Some((name.strip_suffix('+').unwrap_or(name), &text[at + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// Whether the word `arg` is an assignment that appends (`NAME+=value`).
pub(crate) fn appends(arg: &Arg) -> bool {
    let (Arg::Known(text) | Arg::Template { text, .. }) = arg else {
        return false;
    };
    let mut depth = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => return text[..at].ends_with('+'),
            _ => {}
        }
    }
    false
}

/// Returns the name and the value of a word that is a `NAME=value` assignment.
///
/// Examples are `env 'PS4=…'` and `export "PS4=…"`.
pub(crate) fn word(arg: &Arg) -> Option<(String, Arg)> {
    match arg {
        Arg::Known(text) => assignment(text)
            .map(|(name, value)| (variable(name).to_string(), Arg::Known(value.to_string()))),
        Arg::Template { text, source, runs } => assignment(text).map(|(name, value)| {
            let written = assignment(source).map_or(&**source, |(_, value)| value);
            (
                variable(name).to_string(),
                Arg::Template {
                    text: value.to_string(),
                    source: written.into(),
                    runs: *runs,
                },
            )
        }),
        Arg::Unknown(_) | Arg::Input | Arg::Null => None,
    }
}

/// Whether a command sets a variable of [`VARIABLES`] by reading or printing.
///
/// Examples are `read PS4` and `printf -v PS4 …`. The value it sets is one the
/// line does not show.
pub(crate) fn read_into(program: &str, args: &[Arg]) -> bool {
    let names = |at: usize| {
        args.get(at)
            .and_then(Arg::known)
            .is_some_and(|name| VARIABLES.contains(&variable(name)))
    };
    match program {
        "read" | "mapfile" | "readarray" => (0..args.len()).any(names),
        "printf" => args.iter().enumerate().any(|(at, arg)| {
            arg.known().is_some_and(|word| {
                word == "-v" && names(at + 1)
                    || word
                        .strip_prefix("-v")
                        .is_some_and(|n| VARIABLES.contains(&variable(n)))
            })
        }),
        _ => false,
    }
}

/// Whether each expansion in `value` names a variable the shell sets to plain
/// text.
///
/// The expansions are taken as written.
fn plain(value: &Arg, split: &Split) -> bool {
    let Arg::Template { source, .. } = value else {
        return false;
    };
    if source.contains('`') {
        return false;
    }
    let mut rest: &str = source;
    while let Some((_, after)) = rest.split_once('$') {
        // `$$`, the shell's own number.
        if let Some(next) = after.strip_prefix('$') {
            rest = next;
            continue;
        }
        let (name, next) = if let Some(braced) = after.strip_prefix('{') {
            let Some((name, next)) = braced.split_once('}') else {
                return false;
            };
            (subscripted(name), next)
        } else {
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            after.split_at(end)
        };
        let place = PLACES.contains(&name)
            && !split.is_reassigned(name)
            && (name != "PWD" || split.pwd_is_plain());
        if !(PLAIN.contains(&name) || place) {
            return false;
        }
        rest = next;
    }
    true
}

/// Returns `FUNCNAME[0]` as `FUNCNAME`.
///
/// The subscript is a number, `@` or `*`.
///
/// Any other subscript is arithmetic, which can hold code.
fn subscripted(name: &str) -> &str {
    match name.split_once('[') {
        Some((base, index))
            if index.strip_suffix(']').is_some_and(|index| {
                index == "@" || index == "*" || index.chars().all(|c| c.is_ascii_digit())
            }) =>
        {
            base
        }
        Some(_) => "[",
        None => name,
    }
}

/// Reads `text`, the value of a variable the shell expands later.
///
/// It is read as the script its `$(…)` and backticks are: in double quotes,
/// as the shell expands it, with the text around them harmless. It runs when
/// something happens, in this shell or a subshell that has moved.
///
/// Only the text around the code is quoted. Inside `$(…)` and backticks the
/// shell reads a script of its own. There a quote or a backslash means what
/// it means anywhere (`$(rm -rf "$HOME")`), so it is kept as written.
fn later(split: &mut Split, text: &str, depth: usize) {
    let Some(quoted) = quote(text) else {
        split.problem(
            Rule::Unreadable,
            "sets a variable the shell runs later to code the guard cannot read to its end",
            Some(text),
        );
        return;
    };
    later_script(split, &quoted, depth);
}

/// Reads `script`, the value of a variable the shell runs as it is.
///
/// An example is `PROMPT_COMMAND`. It is read as the action of a `trap` is: a
/// body, run when something happens, in this shell.
fn later_script(split: &mut Split, script: &str, depth: usize) {
    split.enter_branches(1);
    split.enter_bodies(1);
    let began = split.begin_later();
    unit::script_in(split, script, Shell::Posix, depth + 1, RunsIn::OwnProcess);
    split.leave_branches(1);
    split.leave_bodies(1);
    split.end_later(began, ActionCopied::BySubshells);
}

/// How deep `$(…)`, `${…}`, backticks and quotes may nest in a value.
///
/// Past this depth the value is not read.
const NESTING: usize = 32;

/// Returns `text` as a command that keeps its code and quotes the rest.
///
/// The answer is `None` when where a piece of code ends is not certain. A
/// piece the guard would cut short could hide the rest of it. The code is
/// read to its end by the quotes, `${…}` and nested `$(…)` it holds. A
/// piece that holds a here-document, a `case`, a comment or a funsub is not
/// read.
pub(crate) fn quote(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut quoted = String::with_capacity(text.len() + 4);
    quoted.push_str(": \"");
    let mut at = 0;
    while at < bytes.len() {
        let end = match bytes[at] {
            b'$' if bytes.get(at + 1) == Some(&b'(') => {
                Some(skip(bytes, at + 2, Closer::Paren, 0)?)
            }
            b'`' => Some(skip(bytes, at + 1, Closer::Back, 0)?),
            _ => None,
        };
        if let Some(end) = end {
            quoted.push_str(&text[at..end]);
            at = end;
            continue;
        }
        // One character, which may be more than one byte.
        let width = text[at..].chars().next().map_or(1, char::len_utf8);
        // A `$` that opens no code is text. Written `\$`, it cannot join the
        // `$(` that follows it into a `$$` (the shell's number) and a `(`.
        // But `${` stays, so a funsub is still seen.
        let text_dollar = bytes[at] == b'$' && bytes.get(at + 1) != Some(&b'{');
        if text_dollar || matches!(bytes[at], b'"' | b'\\') {
            quoted.push('\\');
        }
        quoted.push_str(&text[at..at + width]);
        at += width;
    }
    quoted.push('"');
    Some(quoted)
}

/// What closes the construct [`skip`] reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Closer {
    /// Marks the `)` that closes `$(`.
    Paren,
    /// Marks the `}` that closes `${`.
    Brace,
    /// Marks the `"` that closes a double quote.
    Double,
    /// The closing backtick.
    Back,
}

/// Returns the index after what closes the construct opened just before `at`.
///
/// It is read as the shell does. A backslash takes the next character.
/// Quotes, `${…}`, `$(…)` and backticks are read to their ends. It is `None`
/// when it does not end, is nested too deep, or holds what the guard does not
/// read to its end (see [`quote`]).
fn skip(text: &[u8], start: usize, closer: Closer, depth: usize) -> Option<usize> {
    if depth > NESTING {
        return None;
    }
    let mut parens = 0_usize;
    let mut at = start;
    while at < text.len() {
        let c = text[at];
        let before = at.checked_sub(1).map(|prior| text[prior]);
        match (c, closer) {
            (b'\\', _) => at += 2,
            // Backticks end at the next quote of their own kind, as bash
            // reads them.
            (b'\'' | b'"', Closer::Back) => at = quoted(text, at)?,
            (b'\'', Closer::Paren | Closer::Brace) => at = quoted(text, at)?,
            (b'"', Closer::Double) => return Some(at + 1),
            (b'"', _) => at = skip(text, at + 1, Closer::Double, depth + 1)?,
            (b'`', Closer::Back) => return Some(at + 1),
            (b'`', _) => at = skip(text, at + 1, Closer::Back, depth + 1)?,
            (b'$', Closer::Back) => at += 1,
            (b'$', _) => match text.get(at + 1) {
                Some(b'(') => at = skip(text, at + 2, Closer::Paren, depth + 1)?,
                // A funsub: code that ends at a `}` the guard cannot place.
                Some(b'{') if matches!(text.get(at + 2), Some(b' ' | b'\t' | b'\n' | b'|')) => {
                    return None;
                }
                Some(b'{') => at = skip(text, at + 2, Closer::Brace, depth + 1)?,
                // `$'…'`: a quoted string in which `\'` is a quote.
                Some(b'\'') if closer != Closer::Double => at = ansi(text, at + 2)?,
                _ => at += 1,
            },
            (b'}', Closer::Brace) | (b')', Closer::Paren) if parens == 0 => return Some(at + 1),
            (b'(', Closer::Paren) => {
                parens += 1;
                at += 1;
            }
            (b')', Closer::Paren) => {
                parens -= 1;
                at += 1;
            }
            // Code with a here-document, a comment or a `case` has a `)`
            // or a line that is not its own.
            (b'<', Closer::Paren) if text.get(at + 1) == Some(&b'<') => return None,
            (b'#', Closer::Paren)
                if before.is_none_or(|prior| {
                    prior.is_ascii_whitespace() || matches!(prior, b';' | b'&' | b'|' | b'(')
                }) =>
            {
                return None;
            }
            (b'c', Closer::Paren)
                if text[at..].starts_with(b"case")
                    && !before.is_some_and(letter)
                    && !text.get(at + 4).copied().is_some_and(letter) =>
            {
                return None;
            }
            _ => at += 1,
        }
    }
    None
}

/// Whether `byte` is part of a word.
fn letter(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Returns the index after the quote that closes the one opened at `at`.
///
/// A `'` ends at the next `'`. A `"` ends at the next `"` a backslash does not
/// take.
fn quoted(text: &[u8], at: usize) -> Option<usize> {
    let quote = text[at];
    let mut rest = at + 1;
    while rest < text.len() {
        match text[rest] {
            b'\\' if quote == b'"' => rest += 2,
            byte if byte == quote => return Some(rest + 1),
            _ => rest += 1,
        }
    }
    None
}

/// Returns the index after the `'` that ends a `$'…'` string.
///
/// The string's text begins at `at`. A backslash takes the next character.
fn ansi(text: &[u8], at: usize) -> Option<usize> {
    let mut rest = at;
    while rest < text.len() {
        match text[rest] {
            b'\\' => rest += 2,
            b'\'' => return Some(rest + 1),
            _ => rest += 1,
        }
    }
    None
}
