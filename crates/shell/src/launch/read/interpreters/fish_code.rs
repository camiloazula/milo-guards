//! What fish runs: its `-c` commands and its init commands.
//!
//! This file also reads the options that may hold them.

use super::{generic_script, Launch};
use crate::located::Source;
use crate::unit::Arg;
use crate::words::fish_words::{self, Spelling};
use crate::Shell;

/// What fish is given to run, in the order it runs it.
///
/// - The commands of `-C` (`--init-command`), then those of `-c`
///   (`--command`), each by where it is.
/// - A dynamic word among the options, which may be one.
///
/// A long option is read by any prefix of its name that no other starts
/// with. Its value is the word after it, or attached.
pub(crate) struct FishCodes {
    pub codes: Vec<(Arg, Source)>,
    /// How many of them are `-c`'s.
    ///
    /// With none, fish goes on to run what it is handed, or to read its input.
    pub commands: usize,
    pub unknown: Option<Arg>,
    /// The files it writes its own output to.
    ///
    /// Each is a file as `getopt_long` reads its value:
    ///
    /// - `-o` (`--debug-output`): the debug output
    /// - `-p` (`--profile`) and `--profile-startup`: the profile of what it
    ///   runs
    pub files: Vec<Arg>,
}

pub(super) const FISH_LONG: [&str; 17] = [
    "command",
    "init-command",
    "debug",
    "debug-output",
    "debug-stack-frames",
    "features",
    "help",
    "interactive",
    "login",
    "no-config",
    "no-execute",
    "print-debug-categories",
    "print-rusage-self",
    "private",
    "profile",
    "profile-startup",
    "version",
];

/// Returns the long option of fish that `name` names.
///
/// It names it exactly, or by being a prefix of only that option.
pub(super) fn fish_option(name: &str) -> Option<&'static str> {
    if let Some(exact) = FISH_LONG.iter().find(|full| **full == name) {
        return Some(exact);
    }
    let mut starts = FISH_LONG
        .iter()
        .filter(|full| !name.is_empty() && full.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether the long option `option` of fish takes a value.
pub(super) fn fish_valued(option: &str) -> bool {
    matches!(
        option,
        "command"
            | "init-command"
            | "debug"
            | "debug-output"
            | "debug-stack-frames"
            | "features"
            | "profile"
            | "profile-startup"
    )
}

pub(crate) fn fish_codes(args: &[Arg]) -> FishCodes {
    let mut found = FishFound::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            found.unknown.get_or_insert_with(|| arg.clone());
            continue;
        };
        if text == "--" || text == "-" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            found.long(arg, long, &mut iter);
        } else if text.len() > 1 && text.starts_with('-') {
            found.letters(arg, &text[1..], &mut iter);
        } else {
            break;
        }
    }
    let count = found.commands.len();
    found.init.extend(found.commands);
    FishCodes {
        codes: found.init,
        commands: count,
        unknown: found.unknown,
        files: found.files,
    }
}

/// What [`fish_codes`] has found so far among fish's options.
#[derive(Default)]
struct FishFound {
    /// The code of each `-C` (`--init-command`).
    init: Vec<(Arg, Source)>,
    /// The code of each `-c` (`--command`).
    commands: Vec<(Arg, Source)>,
    /// The files fish writes its own output to (see [`FishCodes::files`]).
    files: Vec<Arg>,
    /// The first word the guard cannot read as an option.
    unknown: Option<Arg>,
}

impl FishFound {
    /// Reads fish's long option `long`, the word `arg`.
    ///
    /// Its value is taken from `iter` when it is not joined to it.
    fn long(&mut self, arg: &Arg, long: &str, iter: &mut std::slice::Iter<'_, Arg>) {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let Some(option) = fish_option(name) else {
            self.unknown.get_or_insert_with(|| arg.clone());
            return;
        };
        if !fish_valued(option) {
            return;
        }
        let found = match value {
            Some(value) => Some((Arg::Known(value.to_string()), Source::part(arg, value))),
            None => iter.next().map(|code| (code.clone(), Source::arg(code))),
        };
        match (option, found) {
            ("command", Some(code)) => self.commands.push(code),
            ("init-command", Some(code)) => self.init.push(code),
            ("debug-output" | "profile" | "profile-startup", Some((file, _))) => {
                self.files.push(file);
            }
            _ => {}
        }
    }

    /// Reads a cluster of fish's short options, the word `arg` without its dash
    /// (`letters`).
    ///
    /// The first that takes a value takes the rest of the word, or the next
    /// word of `iter`.
    fn letters(&mut self, arg: &Arg, letters: &str, iter: &mut std::slice::Iter<'_, Arg>) {
        for (at, letter) in letters.char_indices() {
            let rest = &letters[at + letter.len_utf8()..];
            if "cCdDfop".contains(letter) {
                let found = if rest.is_empty() {
                    iter.next().map(|code| (code.clone(), Source::arg(code)))
                } else {
                    Some((Arg::Known(rest.to_string()), Source::part(arg, rest)))
                };
                match (letter, found) {
                    ('c', Some(code)) => self.commands.push(code),
                    ('C', Some(code)) => self.init.push(code),
                    ('o' | 'p', Some((file, _))) => self.files.push(file),
                    _ => {}
                }
                break;
            }
        }
    }
}

/// Returns what fish does with what it is given to run.
///
/// All of it is one script, as fish reads every command in one parser. So a
/// `cd` or a `set` carries to the next. Each is also read on its own, as
/// fish parses each alone. That way no construct that the shell grammar
/// reads across the joins (a heredoc, a quote, a backtick, a backslash)
/// hides the next. A line with many (see `MAX_FISH_CODES`) is not read.
///
/// A dynamic command is one more. A dynamic word among the options makes the
/// line unknown. With no `-c`, fish runs what it is handed besides, or reads
/// its input. Either is unknown for a script named by a relative path, since
/// the `-C` commands may have changed the folder. It is `None` when it is given
/// no command.
pub(super) fn fish(key: &str, args: &[Arg]) -> Option<Launch> {
    let FishCodes {
        codes,
        commands: given,
        unknown,
        ..
    } = fish_codes(args);
    if codes.is_empty() {
        return unknown.map(Launch::Unread);
    }
    // What fish reads in a way the grammar does not is spelled the grammar's
    // way; what cannot be is taken as written, and the line is unknown.
    let mut unsure = false;
    let codes: Vec<(Arg, Source)> = codes
        .into_iter()
        .map(|(code, source)| match &code {
            Arg::Known(text) => match fish_words::to_posix(text) {
                Spelling::Same => (code, source),
                Spelling::Other(spelled) => (Arg::Known(spelled), Source::NONE),
                Spelling::Unsure => {
                    unsure = true;
                    (code, source)
                }
            },
            _ => (code, source),
        })
        .collect();
    let launch = if codes.len() == 1 && unknown.is_none() {
        let (code, source) = codes.into_iter().next()?;
        Launch::Script(Shell::Posix, code, source)
    } else {
        let known: Vec<&str> = codes.iter().filter_map(|(code, _)| code.known()).collect();
        let mut commands: Vec<Arg> = Vec::new();
        if known.len() > 1 {
            commands.push(Arg::Known(known.join("\n")));
        }
        commands.extend(codes.iter().map(|(code, _)| code.clone()));
        commands.extend(unknown.map(|word| Arg::Unknown(word.text().to_string())));
        Launch::Commands {
            shell: Shell::Posix,
            commands,
            moves: false,
        }
    };
    let launch = if given > 0 {
        launch
    } else {
        Launch::Either(Box::new(launch), Box::new(handed(key, args)))
    };
    Some(if unsure {
        Launch::Unsure(UNREAD_FISH, Box::new(launch))
    } else {
        launch
    })
}

/// Returns what fish runs after its `-C` commands, given no `-c`.
///
/// It runs what it is handed besides, or its input. A script named by a
/// relative path is unknown, since the `-C` commands may have changed the
/// folder.
fn handed(key: &str, args: &[Arg]) -> Launch {
    let mut script = None;
    let then = generic_script(key, args, &mut script);
    match (script, &then) {
        (Some(script), Launch::Itself)
            if !script
                .known()
                .is_some_and(|text| text.starts_with(['/', '~'])) =>
        {
            Launch::Unread(script)
        }
        _ => then,
    }
}

/// What a line says of a fish command it cannot hand the grammar exactly.
pub(crate) const UNREAD_FISH: &str = "holds fish syntax the guard does not read";
