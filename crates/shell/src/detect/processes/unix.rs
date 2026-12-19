//! Judges `killall` and `pkill`.
//!
//! This reads their options, the names or patterns they stop and the signals
//! they send.

use super::names::{
    names_process, process_name, wildcard_needs_literal, PROTECTING_COMMAND_LINES,
    PROTECTING_PROCESSES, SYSTEM_COMMAND_LINES, SYSTEM_PROCESSES,
};
use super::ProcessNames;
use crate::detect::regex;
use crate::detect::Checker;
use crate::unit::Arg;
use crate::Rule;

/// What a word with one dash is to [`KillOptions::read`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum OneDash {
    /// Letters, each a short option (`pkill`, BSD's `killall`).
    Letters,
    /// A long option when it fits one, and letters otherwise.
    ///
    /// This is how psmisc's `killall` reads options, with `getopt_long_only`.
    LongFirst,
}

impl Checker<'_> {
    /// Judges `killall`, which takes names as written, or regular expressions with `-r`.
    pub(crate) fn judge_killall(&mut self, args: &[Arg]) {
        // psmisc's `killall` also takes its long options with one dash (`-user
        // me`, `-ignore-case`, `-context x`). The BSD one reads those as
        // letters, so a line is read both ways and the riskier counts.
        let letters = KillOptions::read(args, "suyoZctn", &KILLALL_LONGS, OneDash::Letters);
        let words = KillOptions::read(args, "suyoZctn", &KILLALL_LONGS, OneDash::LongFirst);
        self.judge_killall_options(&letters);
        if words != letters {
            self.judge_killall_options(&words);
        }
    }

    fn judge_killall_options(&mut self, options: &KillOptions<'_>) {
        let kind = if options.has("r") || options.has("m") || options.has("regexp") {
            ProcessNames::Regex {
                exact: false,
                ignore_case: options.has("I") || options.has("ignore-case"),
                full: false,
                dotnet: false,
            }
        } else {
            ProcessNames::Literal
        };
        // `-c name` is a name too, judged as the operands are.
        let mut names = options.operands.clone();
        names.extend(options.values("c"));
        let picks = if ["u", "user"].iter().any(|name| options.has_value(name)) {
            Some("stops every process of a user")
        } else if options.has_value("t") {
            Some("stops every process on a terminal")
        } else if ["Z", "context"].iter().any(|name| options.has_value(name)) {
            // `-Z` makes the names optional and stops every process whose
            // security context matches, as `-u` does for a user.
            Some("stops every process a filter picks")
        } else {
            None
        };
        self.judge_stop_all(&names, kind, picks);
    }

    /// Judges `pkill`, which takes regular expressions searched for in each name.
    pub(crate) fn judge_pkill(&mut self, args: &[Arg]) {
        let options = KillOptions::read(args, "uUGgPstFjMNqrO", &PKILL_LONGS, OneDash::Letters);
        if options.has("v") || options.has("inverse") {
            // Everything but what matches. What a pattern or a selection names
            // (`-P 1234`, `-F pids.txt`, `-t tty`) is the only thing left
            // running. With neither, the program is an error.
            self.add_finding(
                Rule::StopSystem,
                "stops every process but the ones it names",
                options.operands.first().copied(),
            );
            return;
        }
        let kind = ProcessNames::Regex {
            exact: options.has("x") || options.has("exact"),
            ignore_case: options.has("i") || options.has("ignore-case"),
            full: options.has("f") || options.has("full"),
            dotnet: false,
        };
        let user = ["u", "U", "G", "euid", "uid", "group"]
            .iter()
            .any(|name| options.has_value(name));
        // Given no pattern, a selection stops everything it picks: a user's
        // processes, the children of `init`, every process older than a
        // second, a terminal's.
        let picks = if user {
            Some("stops every process of a user")
        } else if picks_without_pattern(&options) {
            Some("stops every process a filter picks")
        } else {
            None
        };
        self.judge_stop_all(&options.operands, kind, picks);
    }

    /// Judges the names a stop is given, or what a nameless selection stops.
    ///
    /// `picks` says what the selection picks.
    fn judge_stop_all(&mut self, names: &[&Arg], kind: ProcessNames, picks: Option<&str>) {
        if names.is_empty() {
            if let Some(reason) = picks {
                self.add_finding(Rule::StopSystem, reason, None);
            }
            return;
        }
        for name in names {
            self.judge_stop_named(name, kind);
        }
    }

    /// Judges one name or pattern a stop is given.
    pub(super) fn judge_stop_named(&mut self, name: &Arg, kind: ProcessNames) {
        let Some(text) = name.known() else {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes named only when it runs",
                Some(name),
            );
            return;
        };
        let everything = match kind {
            ProcessNames::Literal => false,
            ProcessNames::Regex { .. } => !regex::needs_literal(text),
            ProcessNames::Wildcard => !wildcard_needs_literal(&process_name(text)),
        };
        if everything {
            self.add_finding(Rule::StopSystem, "stops every process", Some(name));
            return;
        }
        let [system, protecting] = names_process(
            text,
            kind,
            [
                (&SYSTEM_PROCESSES[..], &SYSTEM_COMMAND_LINES[..]),
                (&PROTECTING_PROCESSES[..], &PROTECTING_COMMAND_LINES[..]),
            ],
        );
        if system {
            self.add_finding(
                Rule::StopSystem,
                "stops a process the system needs",
                Some(name),
            );
        }
        if protecting {
            self.add_finding(
                Rule::SystemSettings,
                "stops a service that protects the system",
                Some(name),
            );
        }
    }
}

/// killall's options with a long form.
const KILLALL_LONGS: [LongOption; 15] = [
    LongOption::value("signal"),
    LongOption::value("user"),
    LongOption::value("younger-than"),
    LongOption::value("older-than"),
    LongOption::value("context"),
    LongOption::value("ns"),
    LongOption::flag("regexp"),
    LongOption::flag("exact"),
    LongOption::flag("ignore-case"),
    LongOption::flag("interactive"),
    LongOption::flag("list"),
    LongOption::flag("process-group"),
    LongOption::flag("quiet"),
    LongOption::flag("verbose"),
    LongOption::flag("wait"),
];

/// pkill's options with a long form.
const PKILL_LONGS: [LongOption; 23] = [
    LongOption::value("signal"),
    LongOption::value("euid"),
    LongOption::value("uid"),
    LongOption::value("group"),
    LongOption::value("pgroup"),
    LongOption::value("parent"),
    LongOption::value("session"),
    LongOption::value("terminal"),
    LongOption::value("pidfile"),
    LongOption::value("ns"),
    LongOption::value("nslist"),
    LongOption::value("cgroup"),
    LongOption::value("env"),
    LongOption::value("older"),
    LongOption::value("runstates"),
    LongOption::value("queue"),
    LongOption::flag("inverse"),
    LongOption::flag("exact"),
    LongOption::flag("full"),
    LongOption::flag("newest"),
    LongOption::flag("oldest"),
    LongOption::flag("ignore-case"),
    LongOption::flag("ignore-ancestors"),
];

/// Returns the long options `name` is, written in full or as a prefix that fits.
///
/// A prefix that fits several is an error to the program; it is read as all of
/// them, so that the riskier reading counts.
fn matching<'l>(name: &str, longs: &'l [LongOption]) -> Vec<&'l LongOption> {
    match longs.iter().find(|full| full.name == name) {
        Some(full) => vec![full],
        None if name.is_empty() => Vec::new(),
        None => longs
            .iter()
            .filter(|full| full.name.starts_with(name))
            .collect(),
    }
}

/// A long option, and whether it takes a value.
struct LongOption {
    pub(super) name: &'static str,
    pub(super) value: bool,
}

impl LongOption {
    pub(super) const fn value(name: &'static str) -> Self {
        Self { name, value: true }
    }

    const fn flag(name: &'static str) -> Self {
        Self { name, value: false }
    }
}

/// The options and operands of `killall` or `pkill`, read as they read them:
///
/// - bundled letters
/// - `-u me` or `-ume`, `--user me` or `--user=me`
/// - a signal (`-9`, `-HUP`)
/// - long options that may be abbreviated
#[derive(PartialEq)]
struct KillOptions<'a> {
    operands: Vec<&'a Arg>,
    /// Every option given, by its short letter or full long name.
    ///
    /// Each comes with the value it was given, if any.
    given: Vec<(String, Option<Arg>)>,
}

impl<'a> KillOptions<'a> {
    /// Reads the options of a `killall` or `pkill` from `args`.
    ///
    /// With [`OneDash::LongFirst`], a word with one dash that fits a long option
    /// is that option (`killall -user me`). Otherwise it is letters.
    pub(super) fn read(
        args: &'a [Arg],
        short_values: &str,
        longs: &[LongOption],
        one_dash: OneDash,
    ) -> Self {
        let mut options = Self {
            operands: Vec::new(),
            given: Vec::new(),
        };
        let mut iter = args.iter();
        let mut reading = true;
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known().filter(|_| reading) else {
                options.operand(arg, iter.as_slice());
                continue;
            };
            if text == "--" {
                reading = false;
            } else if let Some(long) = text.strip_prefix("--") {
                options.long(long, longs, &mut iter);
            } else if text.len() > 1 && text.starts_with('-') {
                // With one dash, the word is a long option when it fits one
                // (and is not a signal) and letters otherwise, as
                // `getopt_long_only` reads it.
                let word = &text[1..];
                let fits = word.chars().count() > 1
                    && !is_signal(word)
                    && !matching(word.split_once('=').map_or(word, |(name, _)| name), longs)
                        .is_empty();
                if one_dash == OneDash::LongFirst && fits {
                    options.long(word, longs, &mut iter);
                } else {
                    options.bundle(word, short_values, &mut iter);
                }
            } else {
                options.operand(arg, iter.as_slice());
            }
        }
        options
    }

    /// Reads a long option, written after `--`, or after one `-` when it fits.
    ///
    /// `getopt_long` takes the name as written, or else any prefix that fits
    /// a long option. A prefix that fits several is read as all of them (see
    /// [`matching`]).
    fn long(&mut self, long: &str, longs: &[LongOption], iter: &mut std::slice::Iter<'a, Arg>) {
        let name = long.split_once('=').map_or(long, |(name, _)| name);
        let found = matching(name, longs);
        if found.is_empty() {
            self.given.push((name.to_string(), None));
            return;
        }
        let value = if found.iter().any(|full| full.value) {
            match long.split_once('=') {
                Some((_, value)) => Some(Arg::Known(value.to_string())),
                None => iter.next().cloned(),
            }
        } else {
            None
        };
        for full in found {
            let value = value.clone().filter(|_| full.value);
            self.given.push((full.name.to_string(), value));
        }
    }

    /// Takes the first operand, and every word after it, as operands.
    ///
    /// macOS and BSD `killall` and `pkill` stop reading options at the first
    /// name. So each later word, a `-u` and its user included, is a name
    /// there. GNU `pkill` reads on and takes them as options. The words are
    /// options here too, so that both readings are judged and the riskier
    /// counts.
    fn operand(&mut self, arg: &'a Arg, rest: &'a [Arg]) {
        if self.operands.is_empty() {
            self.operands.push(arg);
            self.operands.extend(rest);
        }
    }

    /// Reads the letters after one `-`.
    fn bundle(&mut self, letters: &str, short_values: &str, iter: &mut std::slice::Iter<'a, Arg>) {
        // A signal, not letters: `-9`, `-KILL`, `-SIGHUP`, `-USR1`. A bundle
        // of capitals and digits that is not one is letters: `-P1` is
        // `-P 1`, `-U0` is `-U 0`.
        if is_signal(letters) {
            return;
        }
        for (at, letter) in letters.char_indices() {
            if short_values.contains(letter) {
                let rest = &letters[at + letter.len_utf8()..];
                let value = if rest.is_empty() {
                    iter.next().cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                self.given.push((letter.to_string(), value));
                return;
            }
            self.given.push((letter.to_string(), None));
        }
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.given.iter().any(|(given, _)| given == name)
    }

    /// Returns whether an option was given a value.
    fn has_value(&self, name: &str) -> bool {
        self.given
            .iter()
            .any(|(given, value)| given == name && value.is_some())
    }

    /// Returns the values an option was given, each time it was.
    pub(super) fn values(&self, name: &str) -> Vec<&Arg> {
        self.given
            .iter()
            .filter(|(given, _)| given == name)
            .filter_map(|(_, value)| value.as_ref())
            .collect()
    }
}

/// The signals a program is given by name, without `SIG`.
const SIGNALS: &[&str] = &[
    "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "IOT", "EMT", "FPE", "KILL", "BUS", "SEGV", "SYS",
    "PIPE", "ALRM", "TERM", "URG", "STOP", "TSTP", "CONT", "CHLD", "CLD", "TTIN", "TTOU", "IO",
    "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "INFO", "USR1", "USR2", "POLL", "PWR", "STKFLT",
    "LOST", "UNUSED", "RTMIN", "RTMAX",
];

/// Returns whether the text after a `-` is a signal.
///
/// It is a number, or a name with or without `SIG` (`HUP`, `SIGHUP`, `USR1`,
/// `RTMIN+3`).
fn is_signal(letters: &str) -> bool {
    if letters.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let name = letters.strip_prefix("SIG").unwrap_or(letters);
    let name = match name.split_once(['+', '-']) {
        Some((base @ ("RTMIN" | "RTMAX"), number))
            if number.chars().all(|c| c.is_ascii_digit()) =>
        {
            base
        }
        _ => name,
    };
    SIGNALS.contains(&name)
}

/// What `$$` picks for a selection of `pkill`.
///
/// `$$` is the number of the shell that runs the line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OwnNumber {
    /// This shell's children only (`-P $$`), read by its source text.
    Children,
    /// A dynamic number, as any other variable is.
    Unknown,
}

/// Returns whether a `pkill` given `options` and no pattern stops every process they pick.
///
/// The selections that pick so are:
/// - the children of `init` or of nothing (`-P 1`);
/// - the processes older than a time, in a state, a control group, a
///   namespace, or with a variable;
/// - a terminal's.
fn picks_without_pattern(options: &KillOptions<'_>) -> bool {
    // A parent, session or process group that is `launchd`'s or `init`'s (1),
    // the caller's own (0), or dynamic. The form `pkill -s 0` is the terminal's
    // processes and the shell that runs this. The form `pkill -P $$`, the
    // children of this shell, is read by its source text.
    let picks = |names: [&str; 2], own: OwnNumber| {
        names.iter().any(|name| {
            options
                .values(name)
                .iter()
                .any(|value| match value.known() {
                    Some(text) => text
                        .split(',')
                        .any(|id| matches!(id.trim().parse::<u64>(), Ok(0 | 1))),
                    None => {
                        !(own == OwnNumber::Children && matches!(value.text(), "$$" | "\"$$\""))
                    }
                })
        })
    };
    picks(["P", "parent"], OwnNumber::Children)
        || picks(["s", "session"], OwnNumber::Unknown)
        || picks(["g", "pgroup"], OwnNumber::Unknown)
        || [
            "older",
            "O",
            "runstates",
            "r",
            "cgroup",
            "ns",
            "nslist",
            "env",
            "t",
            "terminal",
        ]
        .iter()
        .any(|name| options.has(name))
}
