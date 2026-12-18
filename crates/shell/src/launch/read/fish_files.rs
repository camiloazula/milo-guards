//! The files fish writes that a line does not name with a redirect.
//!
//! Some are the output files of its own options (`-o`, `-p`,
//! `--profile-startup`). Others are what its builtins and functions keep for
//! later shells, in a file of its configuration folder:
//!
//! - universal variables, in `fish_variables`: `set -U`, `abbr` before fish
//!   3.6, `fish_add_path` (`fish_user_paths`, universal unless a scope says
//!   otherwise) and `fish_config theme save`;
//! - functions, in `functions/NAME.fish`: `funcsave`, `funced --save`, `alias
//!   --save` and `fish_config prompt save`.
//!
//! Each is read as a write of the file it really writes. The places of `core`
//! then decide what it is: a startup file, a path in the workspace, or
//! somewhere else. The folder is `~/.config/fish`, because the guard reads no
//! environment. A line that moves it with `XDG_CONFIG_HOME` is judged as if it
//! had not. That is as risky as where it writes, or riskier.
//!
//! These files are fish's. Code known to be another shell's is not read for
//! them: `zsh -c`, `bash -c`, csh and tcsh ([`LineShell::Other`]). Where the shell
//! is not known (the top of a line), a `set` is fish's when it has an option
//! bash's does not. That option is `-U`: bash has no such option, and `set --
//! -U x` sets positional parameters, which no option reads past a `--`.
//!
//! An `alias` is fish's with `--save`, which no other shell has. It is fish's
//! with `-s` when it reads as fish's `alias -s NAME BODY`. zsh's `alias -s
//! txt=vim` defines a suffix alias and saves nothing. So a `-s` whose every
//! operand is `NAME=BODY` is zsh's. Inside `fish -c`, either form is a save.

use super::interpreters::{fish_codes, ShellFamily};
use super::wrappers::{OptionPlaces, Takes};
use crate::unit::Arg;

/// What is known of the shell that reads the line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::launch) enum LineShell {
    /// fish's own commands: `fish -c '…'`.
    Fish,
    /// Another shell's: `zsh -c`, `bash -c`, csh and tcsh.
    Other,
    /// Not known: the top of a line.
    Unknown,
}

/// Where fish keeps its universal variables.
const VARIABLES: &str = "~/.config/fish/fish_variables";

/// Where fish keeps the functions it saves.
const FUNCTIONS: &str = "~/.config/fish/functions";

/// One option of a builtin or a function.
///
/// It holds its short letter (a space for none), its long name, and whether it
/// takes a value.
type FishOption = (char, &'static str, Takes);

/// What a command line says of the options in `spec`.
#[derive(Default)]
struct Read<'a> {
    /// The long names of the options given, each once or more, in order.
    ///
    /// A dynamic option is `"?"`.
    flags: Vec<&'static str>,
    /// Those of them given by their long name (`--save`).
    longs: Vec<&'static str>,
    /// The values of the options that take one, by long name.
    values: Vec<(&'static str, Arg)>,
    /// The words that are no option, or follow a `--`.
    operands: Vec<&'a Arg>,
}

impl Read<'_> {
    fn has(&self, name: &str) -> bool {
        self.flags.contains(&name)
    }

    fn long(&self, name: &str) -> bool {
        self.longs.contains(&name)
    }

    fn value(&self, name: &str) -> Option<&Arg> {
        self.values
            .iter()
            .find(|(long, _)| *long == name)
            .map(|(_, value)| value)
    }
}

/// Returns the long option of `spec` that `name` names.
///
/// It names it exactly, or by being the start of only that one option, as
/// `getopt_long` reads it.
fn long_of(spec: &[FishOption], name: &str) -> Option<FishOption> {
    if let Some(exact) = spec.iter().find(|(_, long, _)| *long == name) {
        return Some(*exact);
    }
    let mut starts = spec
        .iter()
        .filter(|(_, long, _)| !name.is_empty() && long.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Reads `args` by `spec`, with options where `places` says.
///
/// An option `spec` does not hold is skipped, and a dynamic word is an operand.
fn read<'a>(args: &'a [Arg], spec: &[FishOption], places: OptionPlaces) -> Read<'a> {
    let mut found = Read::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // `-$x`: a dynamic word may be an option.
            if arg.text().starts_with('-') {
                found.flags.push("?");
            }
            found.operands.push(arg);
            continue;
        };
        if text == "--" {
            found.operands.extend(iter);
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if let Some((_, long, valued)) = long_of(spec, name) {
                found.flags.push(long);
                found.longs.push(long);
                if valued == Takes::Value {
                    let value = match attached {
                        Some(value) => Some(Arg::Known(value.to_string())),
                        None => iter.next().cloned(),
                    };
                    found.values.extend(value.map(|value| (long, value)));
                }
            }
        } else if let Some(letters) = text.strip_prefix('-').filter(|letters| !letters.is_empty()) {
            for (at, letter) in letters.char_indices() {
                let Some((_, long, valued)) = spec.iter().find(|(short, _, _)| *short == letter)
                else {
                    continue;
                };
                found.flags.push(long);
                if *valued == Takes::Value {
                    let rest = &letters[at + letter.len_utf8()..];
                    let value = if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    found.values.extend(value.map(|value| (*long, value)));
                    break;
                }
            }
        } else {
            found.operands.push(arg);
            if places == OptionPlaces::BeforeOperands {
                found.operands.extend(iter);
                break;
            }
        }
    }
    found
}

/// The options of fish's `set`, none of which takes a value.
const SET: [FishOption; 16] = [
    ('U', "universal", Takes::Nothing),
    ('e', "erase", Takes::Nothing),
    ('q', "query", Takes::Nothing),
    ('S', "show", Takes::Nothing),
    ('n', "names", Takes::Nothing),
    ('h', "help", Takes::Nothing),
    ('L', "long", Takes::Nothing),
    ('x', "export", Takes::Nothing),
    ('u', "unexport", Takes::Nothing),
    ('g', "global", Takes::Nothing),
    ('l', "local", Takes::Nothing),
    ('f', "function", Takes::Nothing),
    ('a', "append", Takes::Nothing),
    ('p', "prepend", Takes::Nothing),
    (' ', "path", Takes::Nothing),
    (' ', "unpath", Takes::Nothing),
];

/// The options of fish's `abbr` that matter.
///
/// It marks those that take a value (`-f`, `-r`, `--position`), so that their
/// value is no name.
const ABBR: [FishOption; 14] = [
    ('a', "add", Takes::Nothing),
    ('e', "erase", Takes::Nothing),
    (' ', "rename", Takes::Nothing),
    ('s', "show", Takes::Nothing),
    ('l', "list", Takes::Nothing),
    ('q', "query", Takes::Nothing),
    ('h', "help", Takes::Nothing),
    ('g', "global", Takes::Nothing),
    ('U', "universal", Takes::Nothing),
    ('f', "function", Takes::Value),
    ('r', "regex", Takes::Value),
    (' ', "position", Takes::Value),
    (' ', "set-cursor", Takes::Nothing),
    (' ', "color", Takes::Value),
];

/// The options of `fish_add_path`, none of which takes a value.
const ADD_PATH: [FishOption; 9] = [
    ('h', "help", Takes::Nothing),
    ('g', "global", Takes::Nothing),
    ('U', "universal", Takes::Nothing),
    ('P', "path", Takes::Nothing),
    ('a', "append", Takes::Nothing),
    ('p', "prepend", Takes::Nothing),
    ('v', "verbose", Takes::Nothing),
    ('n', "dry-run", Takes::Nothing),
    ('m', "move", Takes::Nothing),
];

const ALIAS: [FishOption; 2] = [('s', "save", Takes::Nothing), ('h', "help", Takes::Nothing)];

const FUNCED: [FishOption; 4] = [
    ('e', "editor", Takes::Value),
    ('i', "interactive", Takes::Nothing),
    ('s', "save", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

const FUNCSAVE: [FishOption; 3] = [
    ('q', "quiet", Takes::Nothing),
    ('d', "directory", Takes::Value),
    ('h', "help", Takes::Nothing),
];

/// Returns the files that `key`, run with `args`, writes beyond its output.
///
/// They come from fish's own options when `key` is fish, in any shell but
/// cmd. They also come from the builtins and functions above, which only a
/// POSIX shell (`posix`) runs, and only when the code is not known to be
/// another shell's.
pub(in crate::launch) fn written(
    key: &str,
    args: &[Arg],
    posix: bool,
    code: LineShell,
) -> Vec<Arg> {
    if ShellFamily::of(key) == Some(ShellFamily::Fish) {
        return fish_codes(args).files;
    }
    if !posix || code == LineShell::Other {
        return Vec::new();
    }
    match key {
        "set" => set(args),
        "abbr" => abbr(args),
        "alias" => alias(args, code),
        "fish_add_path" => add_path(args),
        "fish_config" => config(args),
        "funced" => funced(args),
        "funcsave" => funcsave(args),
        _ => Vec::new(),
    }
}

/// Returns the file fish writes when a universal variable is set or erased.
///
/// The commands are `set -U NAME …` and `set -Ue NAME`.
///
/// With no name `set -U` lists them, and `-q`, `-S`, `-n` and `-h` read.
fn set(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &SET, OptionPlaces::BeforeOperands);
    let writes = read.has("universal")
        && !["query", "show", "names", "help"]
            .iter()
            .any(|name| read.has(name))
        && !read.operands.is_empty();
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// Returns the variables an `abbr` line saves.
///
/// An abbreviation is added, erased or renamed. Before fish 3.6 each is a
/// universal variable, and the guard cannot tell the version. The flag `-g`
/// keeps it to the session in every version. A name alone (`abbr foo`) adds
/// nothing.
fn abbr(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &ABBR, OptionPlaces::Anywhere);
    let alone = read.flags.is_empty()
        && matches!(read.operands.as_slice(), [name] if name.known().is_some());
    let writes = !["show", "list", "query", "help", "global"]
        .iter()
        .any(|name| read.has(name))
        && !read.operands.is_empty()
        && !alone;
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// Returns what `fish_add_path PATH…` writes when it saves `fish_user_paths`.
///
/// It saves the variable as a universal variable.
///
/// It does unless a scope says otherwise: the last of `-g`, `-U` and `-P` wins,
/// and a dynamic one is a write. The options `-n` and `-h` change nothing, and
/// no path is nothing to add.
fn add_path(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &ADD_PATH, OptionPlaces::Anywhere);
    let scope = read
        .flags
        .iter()
        .copied()
        .rfind(|name| matches!(*name, "global" | "universal" | "path" | "?"));
    let writes = !read.has("help")
        && !read.has("dry-run")
        && !read.operands.is_empty()
        && !matches!(scope, Some("global" | "path"));
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// Returns what `fish_config` writes.
///
/// `fish_config prompt save` writes the prompt functions.
/// `fish_config theme save` writes the colours as universal variables.
///
/// Any other subcommand does not. A dynamic subcommand may be a `save`, and a
/// dynamic first word may be either (`fish_config $sub save`).
fn config(args: &[Arg]) -> Vec<Arg> {
    let saves = match args.get(1) {
        Some(Arg::Known(word)) => word == "save",
        Some(_) => true,
        None => false,
    };
    if !saves {
        return Vec::new();
    }
    let prompt = || function_file(None, Some("fish_prompt"));
    let theme = || Arg::Known(VARIABLES.to_string());
    match args.first() {
        Some(Arg::Known(word)) if word == "prompt" => vec![prompt()],
        Some(Arg::Known(word)) if word == "theme" => vec![theme()],
        Some(Arg::Known(_)) | None => Vec::new(),
        Some(_) => vec![prompt(), theme()],
    }
}

/// Returns the functions `alias --save` writes, one for each name it defines.
///
/// `alias -s` is the same in fish. zsh's suffix alias (`alias -s txt=vim`,
/// every operand a `NAME=BODY`) saves nothing. Where the shell is not known,
/// it is read as zsh's.
fn alias(args: &[Arg], code: LineShell) -> Vec<Arg> {
    let read = read(args, &ALIAS, OptionPlaces::Anywhere);
    let suffix = !read.operands.is_empty()
        && read
            .operands
            .iter()
            .all(|operand| operand.text().contains('='));
    if code == LineShell::Unknown && !read.long("save") && suffix {
        return Vec::new();
    }
    saved(&read, |read| alias_names(&read.operands))
}

/// Returns the functions `funced --save` writes.
///
/// There is one for each name `names` reads from what is left.
fn funced(args: &[Arg]) -> Vec<Arg> {
    saved(&read(args, &FUNCED, OptionPlaces::Anywhere), |read| {
        names(&read.operands)
    })
}

/// Returns the functions `names` finds in `read`, when it saves.
fn saved(read: &Read<'_>, names: impl Fn(&Read<'_>) -> Vec<Option<String>>) -> Vec<Arg> {
    if !read.has("save") || read.has("help") {
        return Vec::new();
    }
    names(read)
        .into_iter()
        .map(|name| function_file(None, name.as_deref()))
        .collect()
}

/// Returns the files `funcsave NAME…` writes, to `functions` or to the folder
/// of `-d`.
fn funcsave(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &FUNCSAVE, OptionPlaces::Anywhere);
    if read.has("help") {
        return Vec::new();
    }
    let folder = read.value("directory");
    names(&read.operands)
        .into_iter()
        .map(|name| function_file(folder, name.as_deref()))
        .collect()
}

/// Returns the names of functions in `operands`, each `None` when it is dynamic.
fn names(operands: &[&Arg]) -> Vec<Option<String>> {
    operands
        .iter()
        .map(|arg| arg.known().map(str::to_string))
        .collect()
}

/// Returns the name `alias` defines: `NAME=BODY` or `NAME BODY`.
///
/// An alias with no body, or with more words than that, defines none in fish.
fn alias_names(operands: &[&Arg]) -> Vec<Option<String>> {
    match operands {
        [first] => match first.known() {
            Some(text) => text
                .split_once('=')
                .filter(|(name, _)| !name.is_empty())
                .map(|(name, _)| vec![Some(name.to_string())])
                .unwrap_or_default(),
            None => vec![None],
        },
        [first, _] => vec![first.known().map(str::to_string)],
        _ => Vec::new(),
    }
}

/// Returns the file `funcsave` writes a function to.
///
/// It is `NAME.fish` in `folder`, or in fish's `functions`. A dynamic name is
/// any file of the folder. With a dynamic folder, the file is dynamic.
fn function_file(folder: Option<&Arg>, name: Option<&str>) -> Arg {
    let file = match name {
        Some(name) => format!("{name}.fish"),
        None => "*.fish".to_string(),
    };
    match folder {
        None => Arg::Known(format!("{FUNCTIONS}/{file}")),
        Some(folder) => {
            let joined = format!("{}/{file}", folder.text().trim_end_matches('/'));
            if folder.known().is_some() {
                Arg::Known(joined)
            } else {
                Arg::Unknown(joined)
            }
        }
    }
}
