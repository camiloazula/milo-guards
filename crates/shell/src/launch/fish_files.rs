//! The files fish writes that a line does not name with a redirect: the
//! output files of its own options (`-o`, `-p`, `--profile-startup`), and
//! what its builtins and functions keep for later shells, which is a file in
//! its configuration folder: `set -U` (universal variables, in
//! `fish_variables`), `abbr` (before fish 3.6 the same), and `funcsave`,
//! `funced --save` and `alias --save` (`functions/NAME.fish`).
//!
//! Each is read as a write of the file it really writes, so that the places
//! of `core` decide what it is (a startup file, a path in the workspace,
//! somewhere else). The folder is `~/.config/fish`: the guard reads no
//! environment, and a line that moves it with `XDG_CONFIG_HOME` is judged
//! as if it had not, which is as risky or riskier than where it writes.
//!
//! A `set` or an `alias` is fish's only when it has an option bash's does
//! not: `set -U` (bash has no such option, and `set -- -U x` sets
//! positional parameters, which no option reads past a `--`), `alias -s`.

use super::interpreters::{fish_codes, shell_family};
use crate::unit::Arg;

/// Where fish keeps its universal variables.
const VARIABLES: &str = "~/.config/fish/fish_variables";

/// Where fish keeps the functions it saves.
const FUNCTIONS: &str = "~/.config/fish/functions";

/// One option of a builtin or a function: its short letter (a space for
/// none), its long name, and whether it takes a value.
type Opt = (char, &'static str, bool);

/// What a command line says of the options in `spec`.
#[derive(Default)]
struct Read<'a> {
    /// The long names of the options given, each once or more.
    flags: Vec<&'static str>,
    /// The values of the options that take one, by long name.
    values: Vec<(&'static str, Arg)>,
    /// The words that are no option, or follow a `--`.
    operands: Vec<&'a Arg>,
}

impl Read<'_> {
    fn has(&self, name: &str) -> bool {
        self.flags.contains(&name)
    }

    fn value(&self, name: &str) -> Option<&Arg> {
        self.values
            .iter()
            .find(|(long, _)| *long == name)
            .map(|(_, value)| value)
    }
}

/// The long option of `spec` that `name` names: exactly, or by the one
/// option it is the start of, as `getopt_long` reads it.
fn long_of(spec: &[Opt], name: &str) -> Option<Opt> {
    if let Some(exact) = spec.iter().find(|(_, long, _)| *long == name) {
        return Some(*exact);
    }
    let mut starts = spec
        .iter()
        .filter(|(_, long, _)| !name.is_empty() && long.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// `args` read by `spec`. A fish function reads its options with `argparse`,
/// which takes them among its operands (`permutes`), the builtin `set` stops
/// at the first operand. An option `spec` does not hold is skipped, and a
/// word only known when it runs is an operand.
fn read<'a>(args: &'a [Arg], spec: &[Opt], permutes: bool) -> Read<'a> {
    let mut found = Read::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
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
                if valued {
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
                if *valued {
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
            if !permutes {
                found.operands.extend(iter);
                break;
            }
        }
    }
    found
}

/// The options of fish's `set`, none of which takes a value.
const SET: [Opt; 16] = [
    ('U', "universal", false),
    ('e', "erase", false),
    ('q', "query", false),
    ('S', "show", false),
    ('n', "names", false),
    ('h', "help", false),
    ('L', "long", false),
    ('x', "export", false),
    ('u', "unexport", false),
    ('g', "global", false),
    ('l', "local", false),
    ('f', "function", false),
    ('a', "append", false),
    ('p', "prepend", false),
    (' ', "path", false),
    (' ', "unpath", false),
];

/// The options of fish's `abbr` that matter, and those that take a value
/// (`-f`, `-r`, `--position`) so that their value is no name.
const ABBR: [Opt; 14] = [
    ('a', "add", false),
    ('e', "erase", false),
    (' ', "rename", false),
    ('s', "show", false),
    ('l', "list", false),
    ('q', "query", false),
    ('h', "help", false),
    ('g', "global", false),
    ('U', "universal", false),
    ('f', "function", true),
    ('r', "regex", true),
    (' ', "position", true),
    (' ', "set-cursor", false),
    (' ', "color", true),
];

const ALIAS: [Opt; 2] = [('s', "save", false), ('h', "help", false)];

const FUNCED: [Opt; 4] = [
    ('e', "editor", true),
    ('i', "interactive", false),
    ('s', "save", false),
    ('h', "help", false),
];

const FUNCSAVE: [Opt; 3] = [
    ('q', "quiet", false),
    ('d', "directory", true),
    ('h', "help", false),
];

/// The files that `key`, run with `args`, writes beyond its output:
/// fish's own options when `key` is fish (in any shell but cmd), and the
/// builtins and functions above, which only a POSIX shell (`posix`) runs.
pub(super) fn written(key: &str, args: &[Arg], posix: bool) -> Vec<Arg> {
    if shell_family(key) == Some("fish") {
        return fish_codes(args).files;
    }
    if !posix {
        return Vec::new();
    }
    match key {
        "set" => set(args),
        "abbr" => abbr(args),
        "alias" => saved(args, &ALIAS, |read| alias_names(&read.operands)),
        "funced" => saved(args, &FUNCED, |read| names(&read.operands)),
        "funcsave" => funcsave(args),
        _ => Vec::new(),
    }
}

/// A universal variable is set or erased: `set -U NAME …`, `set -Ue NAME`.
/// With no name `set -U` lists them, and `-q`, `-S`, `-n` and `-h` read.
fn set(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &SET, false);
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

/// An abbreviation is added, erased or renamed: before fish 3.6 each is a
/// universal variable, and the guard cannot tell the version. `-g` keeps it
/// to the session in every version.
fn abbr(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &ABBR, true);
    let writes = !["show", "list", "query", "help", "global"]
        .iter()
        .any(|name| read.has(name))
        && !read.operands.is_empty();
    if writes {
        vec![Arg::Known(VARIABLES.to_string())]
    } else {
        Vec::new()
    }
}

/// `alias --save` and `funced --save` write a function for each name `names`
/// reads from what is left.
fn saved(args: &[Arg], spec: &[Opt], names: impl Fn(&Read<'_>) -> Vec<Option<String>>) -> Vec<Arg> {
    let read = read(args, spec, true);
    if !read.has("save") || read.has("help") {
        return Vec::new();
    }
    names(&read)
        .into_iter()
        .map(|name| function_file(None, name.as_deref()))
        .collect()
}

/// `funcsave NAME…`, to `functions` or to the folder of `-d`.
fn funcsave(args: &[Arg]) -> Vec<Arg> {
    let read = read(args, &FUNCSAVE, true);
    if read.has("help") {
        return Vec::new();
    }
    let folder = read.value("directory");
    names(&read.operands)
        .into_iter()
        .map(|name| function_file(folder, name.as_deref()))
        .collect()
}

/// The names of functions in `operands`, each `None` when only known when it
/// runs.
fn names(operands: &[&Arg]) -> Vec<Option<String>> {
    operands
        .iter()
        .map(|arg| arg.known().map(str::to_string))
        .collect()
}

/// The name `alias` defines: `NAME=BODY` or `NAME BODY`. An alias with no
/// body, or with more words than that, defines none in fish.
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

/// The file `funcsave` writes a function to: `NAME.fish` in `folder`, or in
/// fish's `functions`. A name only known when it runs is any file of the
/// folder, a folder only known when it runs is only known when it runs.
fn function_file(folder: Option<&Arg>, name: Option<&str>) -> Arg {
    let file = match name {
        Some(name) => format!("{name}.fish"),
        None => "*.fish".to_string(),
    };
    match folder {
        None => Arg::Known(format!("{FUNCTIONS}/{file}")),
        Some(folder) => {
            let joined = format!("{}/{file}", folder.text().trim_end_matches('/'));
            if folder.is_unknown() || !matches!(folder, Arg::Known(_)) {
                Arg::Unknown(joined)
            } else {
                Arg::Known(joined)
            }
        }
    }
}
