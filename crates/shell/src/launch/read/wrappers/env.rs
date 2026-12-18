//! Reads `env`: its assignments, its options and its `-S` string.
//!
//! This file also reads the variables a wrapper sets for the program it runs.

use super::{
    getopt, in_folder, is_assignment_word, Launch, ValuedOption, WrapperWord, ENV_OPTIONS,
};
use crate::located::Source;
use crate::unit::{Arg, Unit};
use crate::{unit, Shell};

/// Returns the command that `rsync -e` (`--rsh`) runs.
///
/// It is also read at the end of a bundle (`-avze 'ssh -p 22'`) or joined
/// (`-essh`, `--rsh=ssh`).
pub(crate) fn rsh(args: &[Arg]) -> Option<Arg> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        if let Some(command) = text.strip_prefix("--rsh=") {
            return Some(Arg::Known(command.to_string()));
        }
        if text == "--rsh" {
            return iter.next().cloned();
        }
        if let Some(bundle) = text
            .strip_prefix('-')
            .filter(|bundle| !bundle.starts_with('-'))
        {
            if bundle.ends_with('e') {
                return iter.next().cloned();
            }
            if let Some(command) = bundle.strip_prefix('e').filter(|rest| !rest.is_empty()) {
                return Some(Arg::Known(command.to_string()));
            }
        }
    }
    None
}

/// Reads `env`: assignments and options, then the program.
///
/// `-C DIR` (`--chdir`) starts it in `DIR`. `-S STRING` (`--split-string`)
/// splits `STRING` into words and reads them again as `env`'s own
/// arguments, in its place. That includes the options in it (`env -S '-C /
/// rm -rf etc'`). The options are read as GNU `getopt_long` reads them:
/// - in a bundle (`-iC DIR`);
/// - with the value joined (`-CDIR`, `-S'…'`);
/// - a long one by any prefix that names it alone (`--ch DIR`, `--chd=DIR`).
pub(crate) fn env(unit: &Unit) -> Launch {
    let args = unit.args.as_slice();
    let mut folder = None;
    let mut options = true;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") if options => {
                options = false;
                at += 1;
            }
            // `-` alone is `-i`.
            Some("-") if options => at += 1,
            Some(text) if options && text.len() > 1 && text.starts_with('-') => {
                let read = getopt(text, args.get(at + 1), &ENV_OPTIONS);
                let used = if matches!(read.word, WrapperWord::Value) {
                    2
                } else {
                    1
                };
                match read.valued {
                    Some(ValuedOption {
                        name: "chdir",
                        value,
                    }) => folder = value,
                    Some(ValuedOption {
                        name: "split-string",
                        value,
                    }) => {
                        return split_string(unit, at, used, value, folder);
                    }
                    _ => {}
                }
                at += used;
            }
            Some(text) if text.contains('=') && !text.starts_with('=') => at += 1,
            // `X=$(f)`, `PATH=$PATH:/x`: a dynamic value makes the word an
            // assignment all the same.
            None if is_assignment_word(arg) => at += 1,
            _ => return in_folder(folder, Launch::Runs(at)),
        }
    }
    Launch::Itself
}

/// Reads `env -S STRING` at `at` as `env` again.
///
/// The words of the string stand in its place.
///
/// The option and its value take `used` words. A dynamic string runs a dynamic
/// command. A word with a `${NAME}` that `env` fills in from its environment is
/// dynamic. So `rm -rf ${HOME}` deletes a dynamic path.
///
/// `env` refuses to split some strings: another `$`, an escape it does not
/// know, a quote left open. Such a string runs nothing, as `env` stops
/// there. It is still read as the shell line it looks like. So a line that
/// only differs from a working one by a typo is not taken as safe.
pub(super) fn split_string(
    unit: &Unit,
    at: usize,
    used: usize,
    value: Option<Arg>,
    folder: Option<Arg>,
) -> Launch {
    let Some(value) = value else {
        return Launch::Itself;
    };
    let Some(text) = value.known() else {
        return in_folder(folder, Launch::Script(Shell::Posix, value, Source::NONE));
    };
    let Ok(words) = env_split(text) else {
        return in_folder(folder, Launch::Script(Shell::Posix, value, Source::NONE));
    };
    let mut again = unit.clone();
    again.args = unit.args[..at]
        .iter()
        .cloned()
        .chain(words)
        .chain(
            unit.args
                .get(at + used..)
                .unwrap_or_default()
                .iter()
                .cloned(),
        )
        .collect();
    Launch::Replace(Box::new(again))
}

/// The answer when `env` refuses an `env -S` string and runs nothing.
///
/// It refuses a `$` not followed by `{NAME}`, an escape it does not know, and a
/// quote left open.
pub(super) struct Refused;

/// Returns the words `env -S` splits `text` into:
///
/// - Blanks separate words.
/// - `'…'` and `"…"` quote.
/// - `\` starts an escape.
/// - A `#` that starts a word ends the string, and so does `\c`.
///
/// GNU's and BSD's `env` both refuse a string they cannot split so. Both fill
/// in `${NAME}` outside single quotes, in the word it stands in, so such a word
/// is dynamic.
pub(super) fn env_split(text: &str) -> Result<Vec<Arg>, Refused> {
    let mut split = EnvWords::default();
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => split.end(),
            (None, '#') if !split.started => break,
            (None, '\'' | '"') => {
                quote = Some(c);
                split.started = true;
            }
            (Some(open), c) if c == open => quote = None,
            (Some('\''), '\\') => match chars.next().ok_or(Refused)? {
                c @ ('\\' | '\'') => split.word.push(c),
                c => {
                    split.word.push('\\');
                    split.word.push(c);
                }
            },
            (Some('\''), c) => split.word.push(c),
            (_, '$') => {
                split.word.push_str(&variable(&mut chars)?);
                split.expands = true;
                split.started = true;
            }
            (_, '\\') => match env_escape(chars.next().ok_or(Refused)?, quote.is_some())? {
                EnvEscape::Char(escaped) => split.push(escaped),
                EnvEscape::EndWord => split.end(),
                EnvEscape::EndString => break,
            },
            (_, c) => split.push(c),
        }
    }
    if quote.is_some() {
        return Err(Refused);
    }
    split.end();
    Ok(split.words)
}

/// The words `env -S` has split a string into so far, by [`env_split`].
#[derive(Default)]
struct EnvWords {
    /// The words split off.
    words: Vec<Arg>,
    /// The word being read.
    word: String,
    /// Whether a word has started, though it may be empty (`''`).
    started: bool,
    /// Whether the word fills in a `${NAME}`.
    expands: bool,
}

impl EnvWords {
    /// Adds `c` to the word, starting it if need be.
    fn push(&mut self, c: char) {
        self.word.push(c);
        self.started = true;
    }

    /// Ends the word, if one has started.
    fn end(&mut self) {
        if !std::mem::take(&mut self.started) {
            return;
        }
        let word = std::mem::take(&mut self.word);
        self.words.push(if std::mem::take(&mut self.expands) {
            Arg::Unknown(word)
        } else {
            Arg::Known(word)
        });
    }
}

/// What a `\` and the character after it do in an `env -S` string.
enum EnvEscape {
    /// They stand for this character.
    Char(char),
    /// They end the word (`\_` outside quotes).
    EndWord,
    /// They end the string (`\c` outside quotes).
    EndString,
}

/// Returns what `\` and `c` do in an `env -S` string.
///
/// `quoted` says they are in double quotes. `env` refuses an escape it does not
/// know.
fn env_escape(c: char, quoted: bool) -> Result<EnvEscape, Refused> {
    Ok(EnvEscape::Char(match c {
        c @ ('\\' | '\'' | '"' | '#' | '$') => c,
        '_' if !quoted => return Ok(EnvEscape::EndWord),
        '_' => ' ',
        'c' if !quoted => return Ok(EnvEscape::EndString),
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\u{b}',
        _ => return Err(Refused),
    }))
}

/// Reads the `{NAME}` after a `$` in an `env -S` string from `chars`.
///
/// The name starts with a letter or `_` and goes on with letters, digits and
/// `_`, closed by `}`. Anything else `env` refuses. It gives `${NAME}` back, as
/// written.
pub(super) fn variable(chars: &mut std::str::Chars<'_>) -> Result<String, Refused> {
    if chars.next() != Some('{') {
        return Err(Refused);
    }
    let mut name = String::from("${");
    loop {
        match chars.next() {
            Some('}') if name.len() > 2 => {
                name.push('}');
                return Ok(name);
            }
            Some(c)
                if c == '_'
                    || c.is_ascii_alphabetic()
                    || (name.len() > 2 && c.is_ascii_digit()) =>
            {
                name.push(c);
            }
            _ => return Err(Refused),
        }
    }
}

/// Returns the variables `env` sets (`X=1`) or unsets (`-u X`) for the program it runs.
///
/// They are read as [`env`] reads its arguments.
pub(crate) fn env_sets(args: &[Arg]) -> Vec<String> {
    let mut names = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        // The words of an `env -S` string are read again as `env`'s own,
        // in its place (see [`env`]).
        if arg.known().is_some_and(|text| {
            text.starts_with('-')
                && getopt(text, None, &ENV_OPTIONS)
                    .valued
                    .is_some_and(|option| option.name == "split-string")
        }) {
            break;
        }
        match arg.known() {
            Some("-u" | "--unset") => {
                names.extend(args.get(at + 1).map(|name| name.text().to_string()));
                at += 2;
            }
            Some("-C" | "--chdir") => at += 2,
            Some(text) if text.starts_with("--unset=") => {
                names.push(text["--unset=".len()..].to_string());
                at += 1;
            }
            // `-uPATH`, and `-iu PATH` (which `env` reads as `-iu` and then
            // a program called `PATH`): the name is attached or next.
            Some(text)
                if text.starts_with('-') && !text.starts_with("--") && text.contains('u') =>
            {
                let rest = text.split_once('u').map_or("", |(_, rest)| rest);
                if rest.is_empty() {
                    names.extend(args.get(at + 1).map(|name| name.text().to_string()));
                } else {
                    names.push(rest.to_string());
                }
                at += 1;
            }
            Some(text) if text.starts_with('-') => at += 1,
            Some(text) if text.contains('=') && !text.starts_with('=') => {
                names.extend(text.split('=').next().map(str::to_string));
                at += 1;
            }
            _ => break,
        }
    }
    names
}

/// Returns the value the wrapper's own word `arg` gives the variable `name`.
///
/// `NAME=value` gives the value. Some words give a dynamic value, kept as
/// written:
///
/// - one whose value is dynamic (`NAME=$x`, `NAME="$(f)"`)
/// - one that appends (`NAME+=value`) to what the line may not know
pub(super) fn value_of(arg: &Arg, name: &str) -> Option<Arg> {
    match arg {
        Arg::Known(text) => {
            let rest = text.strip_prefix(name)?;
            if let Some(value) = rest.strip_prefix('=') {
                Some(Arg::Known(value.to_string()))
            } else {
                rest.starts_with("+=").then(|| Arg::Unknown(text.clone()))
            }
        }
        Arg::Unknown(text) => {
            let rest = text.strip_prefix(name)?;
            (rest.starts_with('=') || rest.starts_with("+=")).then(|| arg.clone())
        }
        Arg::Template { source, .. } => {
            let rest = source.strip_prefix(name)?;
            (rest.starts_with('=') || rest.starts_with("+=")).then(|| arg.clone())
        }
        Arg::Input | Arg::Null => None,
    }
}

/// The most values of `npm_config_call` one runner reads.
///
/// Each is a command it may run. A line that sets more of them is a dynamic
/// command.
pub(super) const MOST_CALLS: usize = 8;

/// Returns what `npx` and `npm exec` run for each value the line gave `npm_config_call`.
///
/// Each command is a reading of the runner. Past [`MOST_CALLS`] of them, it is
/// a dynamic command. It is `None` when the line gave none.
pub(super) fn npm_call_readings(shell: Shell, unit: &Unit) -> Option<Launch> {
    let mut scripts: Vec<&Arg> = Vec::new();
    for (name, script) in unit.argument_variables.iter() {
        if unit::npm_call(name) && !scripts.contains(&script) {
            if scripts.len() == MOST_CALLS {
                let word = Arg::Unknown(script.text().to_string());
                return Some(Launch::Unread(word));
            }
            scripts.push(script);
        }
    }
    let mut launches = scripts
        .into_iter()
        .map(|script| Launch::Script(shell, script.clone(), Source::NONE));
    let first = launches.next()?;
    Some(launches.fold(first, |both, next| {
        Launch::Either(Box::new(both), Box::new(next))
    }))
}

/// Returns the values the wrapper's own arguments give `NODE_OPTIONS`.
///
/// Those are the arguments before the program at `start` (`env NODE_OPTIONS=…
/// node`, `sudo NODE_OPTIONS=… node`, `time NODE_OPTIONS=… node`). A dynamic
/// one is kept as it is.
pub(crate) fn node_options(args: &[Arg], start: usize) -> Vec<Arg> {
    args.iter()
        .take(start)
        .filter_map(|arg| value_of(arg, "NODE_OPTIONS"))
        .collect()
}

/// Returns the values `PYTHONPATH` is given by the wrapper's own arguments, as
/// [`node_options`] reads `NODE_OPTIONS`.
pub(crate) fn python_path(args: &[Arg], start: usize) -> Vec<Arg> {
    args.iter()
        .take(start)
        .filter_map(|arg| value_of(arg, "PYTHONPATH"))
        .collect()
}

/// Returns the values the wrapper's own arguments give `ZIPOPT` and `ZIP`.
///
/// They are kept by name and in order, as [`node_options`] reads
/// `NODE_OPTIONS`.
pub(crate) fn zip_env(args: &[Arg], start: usize) -> Vec<(&'static str, Arg)> {
    args.iter()
        .take(start)
        .flat_map(|arg| {
            ["ZIPOPT", "ZIP"]
                .into_iter()
                .filter_map(move |name| value_of(arg, name).map(|value| (name, value)))
        })
        .collect()
}

/// Returns the variables `env -u` takes out of the environment of the program it runs.
///
/// `-u` is also `--unset`. It is read in a bundle, with the value joined or as
/// the next word, and a long option by any start of its name. This is as
/// [`env`] reads its options: the words before the program at `start`. A
/// dynamic name is `None`, which may be any.
pub(crate) fn env_unset(args: &[Arg], start: usize) -> Vec<Option<String>> {
    let mut names = Vec::new();
    let mut at = 0;
    while at < start {
        let Some(text) = args.get(at).and_then(Arg::known) else {
            at += 1;
            continue;
        };
        if text == "--" {
            break;
        }
        if text.len() < 2 || !text.starts_with('-') {
            at += 1;
            continue;
        }
        let read = getopt(text, args.get(at + 1), &ENV_OPTIONS);
        if let Some(ValuedOption {
            name: "unset",
            value,
        }) = read.valued
        {
            names.push(value.and_then(|value| value.known().map(str::to_string)));
        }
        at += if matches!(read.word, WrapperWord::Value) {
            2
        } else {
            1
        };
    }
    names
}

/// Returns the values the wrapper's own arguments give the `TF_CLI_ARGS` variables.
///
/// The variables are `TF_CLI_ARGS` and `TF_CLI_ARGS_<command>`, kept by name.
/// They are read as [`node_options`] reads `NODE_OPTIONS` (`env
/// TF_CLI_ARGS=-destroy terraform apply`). A dynamic one is kept as it is.
pub(crate) fn tf_cli_args_values(args: &[Arg], start: usize) -> Vec<(String, Arg)> {
    args.iter()
        .take(start)
        .filter_map(|arg| {
            let (name, value) = match arg {
                // A `~` after the `=` of a word the shell may have left as it
                // was (`env GIT_CONFIG_GLOBAL='~/x'`) is read as a folder of
                // that name. The walk reads a quoted `~` the same way (see
                // [`unit::literal_settings_tilde`]).
                Arg::Known(text) => {
                    let (name, value) = text.split_once('=')?;
                    (name, unit::literal_settings_tilde(name, value))
                }
                Arg::Unknown(_) | Arg::Template { .. } => {
                    let (name, _) = arg.text().trim_start_matches(['"', '\'']).split_once('=')?;
                    (name, arg.clone())
                }
                Arg::Input | Arg::Null => return None,
            };
            unit::read_as_arguments(name).then(|| (name.to_string(), value))
        })
        .collect()
}
