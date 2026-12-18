//! Reads `script`, and the files it and `strace` write their output to.

use super::{
    after_getopt, getopt, getopt_script, getopt_word, runs, Getopt, GetoptWord, Launch, Takes,
    WrapperWord, LTRACE_OPTIONS, STRACE_LONG, STRACE_SHORT, TIME_OPTIONS,
};
use crate::launch::read::wrappers::OptionPlaces;
use crate::unit::Arg;
use crate::Shell;
use std::collections::HashSet;

/// The options of `script` that take a value.
///
/// They are util-linux's and the BSDs' (`-t time` on the BSDs and macOS).
/// FreeBSD's `-F pipe` takes one too, and macOS's `-F` none. The reader
/// [`script`] reads it both ways.
pub(super) const SCRIPT_SHORT: &str = "cEIOBTmot";

pub(super) const SCRIPT_LONG: &[&str] = &[
    "command",
    "echo",
    "log-in",
    "log-out",
    "log-io",
    "log-timing",
    "logging-format",
    "output-limit",
];

/// Returns what `script` runs.
///
/// `-c` (`--command`) runs a shell line, wherever it stands, as util-linux
/// reads its options. Otherwise, the words after the file it records to are the
/// command, as on the BSDs and macOS. With `-p` it plays a recording back and
/// runs nothing. The `-F` option takes a value on FreeBSD and none on macOS. So
/// where the two readings differ, both are judged.
pub(crate) fn script(args: &[Arg]) -> Launch {
    let flag = script_with(args, SCRIPT_SHORT);
    let valued = script_with(args, &format!("{SCRIPT_SHORT}F"));
    if flag == valued {
        flag
    } else {
        Launch::Either(Box::new(valued), Box::new(flag))
    }
}

/// Reads `script` as [`script`] does, with the options of `short` taking a
/// value.
pub(super) fn script_with(args: &[Arg], short: &str) -> Launch {
    if let Some(launch) =
        getopt_script(args, Some('c'), "command", short, SCRIPT_LONG, Shell::Posix)
    {
        return launch;
    }
    let Some(file) = after_getopt(args, short, SCRIPT_LONG) else {
        return Launch::Itself;
    };
    if plays_back(&args[..file], short) {
        return Launch::Itself;
    }
    let mut start = file + 1;
    if args.get(start).and_then(Arg::known) == Some("--") {
        start += 1;
    }
    runs(args, Some(start))
}

/// Whether `script`'s options `options` play a recording back.
///
/// They are read with the letters of `short` taking a value. They play back
/// with `-p` as a flag letter in a bundle, before the first letter that
/// takes a value (`-dp`, not `-cpwd` or `-Bperf.log`). The value of an
/// option is never one (`-c -p`).
pub(super) fn plays_back(options: &[Arg], short: &str) -> bool {
    let mut at = 0;
    while let Some(text) = options.get(at).and_then(Arg::known) {
        let Some(bundle) = text.strip_prefix('-').filter(|_| text != "--") else {
            break;
        };
        if !bundle.starts_with('-')
            && bundle
                .chars()
                .take_while(|letter| !short.contains(*letter))
                .any(|letter| letter == 'p')
        {
            return true;
        }
        at += match getopt_word(text, short, SCRIPT_LONG) {
            WrapperWord::Value => 2,
            WrapperWord::Flag | WrapperWord::Operand => 1,
        };
    }
    false
}

/// The options of `script` read for the files it writes.
///
/// They are util-linux's and the BSDs', with the long names util-linux gives
/// them. A long one may be shortened, as `getopt_long` reads it. `-t` takes
/// its file attached on util-linux, and a time on the BSDs. Its value is
/// read as a file either way. The table [`SCRIPT_PIPE`] adds FreeBSD's `-F
/// pipe`.
pub(super) const SCRIPT_OPTIONS: Getopt = Getopt {
    short: &[
        ('c', "command"),
        ('E', "echo"),
        ('I', "log-in"),
        ('O', "log-out"),
        ('B', "log-io"),
        ('T', "log-timing"),
        ('m', "logging-format"),
        ('o', "output-limit"),
        ('t', "timing"),
    ],
    long: SCRIPT_LONGS,
};

/// Lists the options of [`SCRIPT_OPTIONS`] with FreeBSD's `-F pipe`.
///
/// `-F pipe` names a pipe it also writes the session to.
pub(super) const SCRIPT_PIPE: Getopt = Getopt {
    short: &[
        ('c', "command"),
        ('E', "echo"),
        ('I', "log-in"),
        ('O', "log-out"),
        ('B', "log-io"),
        ('T', "log-timing"),
        ('m', "logging-format"),
        ('o', "output-limit"),
        ('t', "timing"),
        ('F', "pipe"),
    ],
    long: SCRIPT_LONGS,
};

/// util-linux `script`'s long options. `--timing` takes its file only after
/// `=`, which [`script_option`] reads.
pub(super) const SCRIPT_LONGS: &[(&str, Takes)] = &[
    ("append", Takes::Nothing),
    ("command", Takes::Value),
    ("echo", Takes::Value),
    ("flush", Takes::Nothing),
    ("force", Takes::Nothing),
    ("help", Takes::Nothing),
    ("log-in", Takes::Value),
    ("log-io", Takes::Value),
    ("log-out", Takes::Value),
    ("log-timing", Takes::Value),
    ("logging-format", Takes::Value),
    ("output-limit", Takes::Value),
    ("quiet", Takes::Nothing),
    ("return", Takes::Nothing),
    ("timing", Takes::Nothing),
    ("version", Takes::Nothing),
];

/// The options of `script` whose value is a file it writes.
pub(super) const SCRIPT_WRITES: [&str; 6] = [
    "log-in",
    "log-out",
    "log-io",
    "log-timing",
    "timing",
    "pipe",
];

/// What a tracer, a recorder or a timer writes its own output to.
///
/// That output is beside the command it runs.
pub(crate) enum ScriptOutput {
    /// A file, written as a redirect writes it.
    File(Arg),
    /// A command a shell runs, given the output on its input.
    ///
    /// An example is `strace -o '|cmd'` (or `'!cmd'`).
    Command(Arg),
}

/// Returns what the program `key` writes its own output to, by `args`.
///
/// - `strace -o` and `ltrace -o` (`--output`);
/// - `time -o` and `gtime -o` (`--output`, with or without `-a`);
/// - `script`'s file (`typescript` when it names none), and the files of its
///   `-B`, `-I`, `-O`, `-T` and `-t` (see [`script_outputs`]).
pub(crate) fn outputs(key: &str, args: &[Arg]) -> Vec<ScriptOutput> {
    match key {
        "strace" => written(args, OptionPlaces::BeforeOperands, strace_option)
            .into_iter()
            .map(strace_output)
            .collect(),
        "ltrace" => written(args, OptionPlaces::BeforeOperands, |text, next| {
            named(getopt(text, next, &LTRACE_OPTIONS), &["output"])
        })
        .into_iter()
        .map(ScriptOutput::File)
        .collect(),
        "time" | "gtime" => written(args, OptionPlaces::BeforeOperands, |text, next| {
            named(getopt(text, next, &TIME_OPTIONS), &["output"])
        })
        .into_iter()
        .map(ScriptOutput::File)
        .collect(),
        "script" => script_outputs(args)
            .into_iter()
            .map(ScriptOutput::File)
            .collect(),
        _ => Vec::new(),
    }
}

/// Returns the values of a program's own options that `read` marks as files it writes.
///
/// The options come before what the program runs. `read` is given each word
/// that starts with a dash and the word after it. It tells what the word is
/// (see [`WrapperWord`]) and the file it names. The value `places` tells whether its
/// options are read among its operands too. Then they are read up to a `--`,
/// as GNU `getopt` reads them.
pub(super) fn written(
    args: &[Arg],
    places: OptionPlaces,
    read: impl Fn(&str, Option<&Arg>) -> (WrapperWord, Option<Arg>),
) -> Vec<Arg> {
    let mut files = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => break,
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                let (word, file) = read(text, args.get(at + 1));
                files.extend(file);
                at += match word {
                    WrapperWord::Flag => 1,
                    WrapperWord::Value => 2,
                    WrapperWord::Operand if places == OptionPlaces::Anywhere => 1,
                    WrapperWord::Operand => break,
                };
            }
            _ if places == OptionPlaces::Anywhere => at += 1,
            _ => break,
        }
    }
    files
}

/// Returns what [`getopt`] read, with the value of an option among `writes`.
pub(super) fn named(read: GetoptWord, writes: &[&str]) -> (WrapperWord, Option<Arg>) {
    let file = read
        .valued
        .filter(|option| writes.contains(&option.name))
        .and_then(|option| option.value);
    (read.word, file)
}

/// Reads `strace`'s option `text` as [`strace`] reads it, and returns the file
/// it names.
///
/// The file is that of `-o` (in a bundle or attached) or `--output` (or
/// `--output=`).
pub(super) fn strace_option(text: &str, next: Option<&Arg>) -> (WrapperWord, Option<Arg>) {
    let word = getopt_word(text, STRACE_SHORT, STRACE_LONG);
    let file = if let Some(long) = text.strip_prefix("--") {
        match long.split_once('=') {
            Some(("output", value)) => Some(Arg::Known(value.to_string())),
            None if long == "output" => next.cloned(),
            _ => None,
        }
    } else {
        let bundle = text.strip_prefix('-').unwrap_or(text);
        bundle
            .char_indices()
            .find(|(_, letter)| STRACE_SHORT.contains(*letter))
            .filter(|(_, letter)| *letter == 'o')
            .and_then(|(at, letter)| match &bundle[at + letter.len_utf8()..] {
                "" => next.cloned(),
                rest => Some(Arg::Known(rest.to_string())),
            })
    };
    (word, file)
}

/// Returns the output `file` of `strace -o`.
///
/// A name that starts with `|` or `!` is a command strace pipes its output to,
/// run by a shell.
pub(super) fn strace_output(file: Arg) -> ScriptOutput {
    match &file {
        Arg::Known(text) => match text.strip_prefix(['|', '!']) {
            Some(command) => ScriptOutput::Command(Arg::Known(command.to_string())),
            None => ScriptOutput::File(file),
        },
        Arg::Template { text, .. } if text.starts_with(['|', '!']) => ScriptOutput::Command(file),
        _ => ScriptOutput::File(file),
    }
}

/// Returns the files `script` writes.
///
/// - The file it records to: the first word after its options, or
///   `typescript` in the folder it runs in when there is none. It is not
///   written when `-p` plays it back (see [`plays_back`]).
/// - The files of `-B`, `-I`, `-O` and `-T` (`--log-io`, `--log-in`,
///   `--log-out`, `--log-timing`), of `-t` and `--timing=`, and of FreeBSD's
///   `-F pipe`.
///
/// They are read wherever they stand, as util-linux reads its options. Both
/// readings of `-F` (see [`script`]) are taken.
pub(super) fn script_outputs(args: &[Arg]) -> Vec<Arg> {
    let mut files: Vec<Arg> = Vec::new();
    let mut seen: HashSet<Arg> = HashSet::new();
    for (short, spec) in [
        (SCRIPT_SHORT.to_string(), &SCRIPT_OPTIONS),
        (format!("{SCRIPT_SHORT}F"), &SCRIPT_PIPE),
    ] {
        let file = after_getopt(args, &short, SCRIPT_LONG);
        let recorded = match file {
            _ if plays_back(&args[..file.unwrap_or(args.len())], &short) => None,
            Some(at) => args.get(at).cloned(),
            None => Some(Arg::Known("typescript".to_string())),
        };
        let options = written(args, OptionPlaces::Anywhere, |text, next| {
            script_option(text, next, spec)
        });
        for file in recorded.into_iter().chain(options) {
            if seen.insert(file.clone()) {
                files.push(file);
            }
        }
    }
    files
}

/// Reads `script`'s option `text` by `spec`, and returns the file it names.
///
/// `--timing=FILE` (or a shorter start of it) names one too.
pub(super) fn script_option(
    text: &str,
    next: Option<&Arg>,
    spec: &Getopt,
) -> (WrapperWord, Option<Arg>) {
    if let Some((name, value)) = text
        .strip_prefix("--")
        .and_then(|long| long.split_once('='))
    {
        if !name.is_empty() && "timing".starts_with(name) {
            return (WrapperWord::Flag, Some(Arg::Known(value.to_string())));
        }
    }
    named(getopt(text, next, spec), &SCRIPT_WRITES)
}
