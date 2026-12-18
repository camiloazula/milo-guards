//! Reads `rake`, `rails` and their templates.
//!
//! This file tells which of their arguments run code or load the project's
//! files.

use super::{fetched, is_ruby, ruby_script, Launch};
use crate::inline_code;
use crate::unit::{Arg, InputReader};

/// Which of rails and rake a line starts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RubyTask {
    /// Names `rails`.
    Rails,
    /// Names `rake`.
    Rake,
}

/// Returns the `rails` or `rake` that `key` and `args` start, with its arguments.
///
/// These start one:
/// - `rails` and `rake` themselves;
/// - `spring rails …` and `spring rake …`, where a dynamic word of `spring` may
///   be either (`Err`);
/// - a Ruby that runs their file (`ruby bin/rails …`).
pub(crate) fn rails_or_rake<'a>(
    key: &str,
    args: &'a [Arg],
) -> Option<Result<(RubyTask, &'a [Arg]), &'a Arg>> {
    match key {
        "rails" => Some(Ok((RubyTask::Rails, args))),
        "rake" => Some(Ok((RubyTask::Rake, args))),
        "spring" => {
            let (first, rest) = args.split_first()?;
            match first.known() {
                Some("rails") => Some(Ok((RubyTask::Rails, rest))),
                Some("rake") => Some(Ok((RubyTask::Rake, rest))),
                Some(_) => None,
                None => Some(Err(first)),
            }
        }
        key if is_ruby(key) => {
            // Where it is looked up is not told, and Windows and macOS read a
            // file's name in any case.
            let (name, rest) = ruby_script(key, args)?;
            match name.as_str() {
                "rails" => Some(Ok((RubyTask::Rails, rest))),
                "rake" => Some(Ok((RubyTask::Rake, rest))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether the program `key` runs the template task of rails or rake.
///
/// The tasks are `app:template` and `rails:template`, whose template is
/// `LOCATION`.
pub(crate) fn runs_template(key: &str, args: &[Arg]) -> bool {
    matches!(rails_or_rake(key, args), Some(Ok((_, rest))) if names_template(rest))
}

/// Whether the program `key` runs `rake` with `args`.
///
/// Such programs are `rake`, `spring rake`, `ruby bin/rake`, and `rails` for a
/// command it hands to rake.
pub(crate) fn runs_rake(key: &str, args: &[Arg]) -> bool {
    match rails_or_rake(key, args) {
        Some(Ok((RubyTask::Rake, _))) => true,
        Some(Ok((RubyTask::Rails, rest))) => !rails_own(rest),
        _ => false,
    }
}

/// Whether `key` runs a `rake` or `rails` that loads the project of its folder.
///
/// rake loads its `Rakefile` and `rakelib`. `rails` loads the application
/// for each command but the ones that load none: `new`, `plugin`,
/// `version`, `help`, no command, and `-h`.
pub(crate) fn loads_rake_project(key: &str, args: &[Arg]) -> bool {
    match rails_or_rake(key, args) {
        Some(Ok((RubyTask::Rake, _))) => true,
        Some(Ok((RubyTask::Rails, rest))) => rest.first().is_some_and(|first| {
            !matches!(
                first.known(),
                Some("new" | "plugin" | "version" | "--version" | "help" | "-h" | "--help")
            )
        }),
        _ => false,
    }
}

/// rake's long options that run code.
///
/// rake's long options are listed by what they take: the code they run, a value
/// that is not code, a value only given joined (`--jobs=4`), or nothing.
pub(super) const RAKE_CODE: [&str; 3] = ["execute", "execute-print", "execute-continue"];

pub(super) const RAKE_VALUE: [&str; 5] = [
    "libdir",
    "rakelibdir",
    "rakelib",
    "require",
    "suppress-backtrace",
];

pub(super) const RAKE_OPTIONAL: [&str; 9] = [
    "describe",
    "directory",
    "jobs",
    "job-stats",
    "rakefile",
    "tasks",
    "where",
    "backtrace",
    "trace",
];

pub(super) const RAKE_FLAG: [&str; 18] = [
    "all",
    "build-all",
    "comments",
    "dry-run",
    "multitask",
    "no-search",
    "nosearch",
    "prereqs",
    "quiet",
    "rules",
    "silent",
    "system",
    "no-system",
    "nosystem",
    "verbose",
    "version",
    "no-deprecation-warnings",
    "help",
];

/// Returns the long option of rake that `name` stands for.
///
/// `name` may be written whole, or as a start of a name only one option has
/// (`--execute-p` is `--execute-print`), as `OptionParser` reads it. It is
/// `None` for a name that no option or more than one starts with.
pub(super) fn rake_long(name: &str) -> Option<&'static str> {
    let all = || {
        RAKE_CODE
            .iter()
            .chain(&RAKE_VALUE)
            .chain(&RAKE_OPTIONAL)
            .chain(&RAKE_FLAG)
            .copied()
    };
    if let Some(exact) = all().find(|known| *known == name) {
        return Some(exact);
    }
    let mut starts = all().filter(|known| !name.is_empty() && known.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(first)
}

/// What rake's options say.
///
/// - The code `-e` and its kin run.
/// - The files, folders and libraries its options name (`-f`, `-C`, `-R`,
///   `-I`).
/// - Whether the line has an option the guard cannot place, a dynamic word, or
///   a library to load (`-r`).
#[derive(Default)]
pub(crate) struct RakeOptions {
    pub(crate) pieces: Vec<Arg>,
    pub(crate) paths: Vec<Arg>,
    /// The values of `-R` and `--rakelibdir`, lists of folders.
    pub(crate) lists: Vec<Arg>,
    pub(crate) unplaced: bool,
    /// Whether `-g` (`--system`) makes rake load the system's rakefiles.
    ///
    /// Those are in `~/.rake`. A later `-G` (`--no-system`) turns it off: the
    /// last of the two counts.
    pub(crate) system: bool,
    /// The `NAME=VALUE` words, which rake sets in its environment, in order.
    pub(crate) variables: Vec<(String, Arg)>,
}

/// Reads the options of rake in `args`, as `OptionParser` reads them.
///
/// - A short one is read in a bundle (`-qe CODE`). When it needs a value
///   (`e`, `p`, `E`, `I`, `R`, `r`), it takes the rest of its word, or the
///   next word.
/// - One that may have a value takes the rest of its word, or the next word
///   when that does not start with a dash. These are `D`, `C`, `j`, `f`,
///   `T`, `W`, and `--describe`, `--directory`, `--jobs`, `--job-stats`,
///   `--rakefile`, `--tasks`, `--where`: those written `-f [FILE]`.
/// - `--trace=[OUT]` and `--backtrace=[OUT]` take only what follows an `=`.
/// - A long one is read by any start of its name only it has.
pub(crate) fn rake_options(args: &[Arg]) -> RakeOptions {
    let mut reading = RakeReading {
        words: args.iter().peekable(),
        found: RakeOptions::default(),
    };
    while let Some(arg) = reading.words.next() {
        let Some(text) = arg.known() else {
            reading.found.unplaced = true;
            break;
        };
        if text == "--" {
            reading.set_variables_after_dashes();
            break;
        }
        let placed = if let Some(long) = text.strip_prefix("--") {
            reading.long_option(long)
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            reading.bundle(bundle)
        } else {
            if let Some((name, value)) = text.split_once('=') {
                // `NAME=VALUE` is set in rake's environment (`\w+` as the
                // name: a word of any other name sets nothing that a reader
                // looks for).
                reading
                    .found
                    .variables
                    .push((name.to_string(), Arg::Known(value.to_string())));
            }
            true
        };
        if !placed {
            break;
        }
    }
    reading.found
}

/// The options of a rake line being read, one word at a time.
struct RakeReading<'a> {
    words: std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    found: RakeOptions,
}

impl RakeReading<'_> {
    /// Returns the value an option that may have one takes.
    ///
    /// It is the next word, when that does not start with a dash.
    fn placed(&mut self) -> Option<Arg> {
        match self.words.peek() {
            Some(next) if next.known().is_some_and(|word| !word.starts_with('-')) => {
                self.words.next().cloned()
            }
            Some(next) if next.known().is_none() => self.words.next().cloned(),
            _ => None,
        }
    }

    /// Notes each `NAME=VALUE` after a `--` that rake sets in its environment.
    ///
    /// After a `--` there are no more options, but rake still sets these.
    fn set_variables_after_dashes(&mut self) {
        for arg in self.words.by_ref() {
            match arg.known() {
                None => self.found.unplaced = true,
                Some(text) => {
                    if let Some((name, value)) = text.split_once('=') {
                        self.found
                            .variables
                            .push((name.to_string(), Arg::Known(value.to_string())));
                    }
                }
            }
        }
    }

    /// Reads the long option `long`, the word without its `--`: whether it
    /// could be placed.
    fn long_option(&mut self, long: &str) -> bool {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let Some(name) = rake_long(name) else {
            self.found.unplaced = true;
            return false;
        };
        if name == "require" {
            self.found.unplaced = true;
            return false;
        }
        match name {
            "system" => self.found.system = true,
            "no-system" | "nosystem" => self.found.system = false,
            _ => {}
        }
        let given = value.map(|value| Arg::Known(value.to_string()));
        let value = if RAKE_CODE.contains(&name) || RAKE_VALUE.contains(&name) {
            given.or_else(|| self.words.next().cloned())
        } else if RAKE_OPTIONAL.contains(&name) && !matches!(name, "backtrace" | "trace") {
            given.or_else(|| self.placed())
        } else {
            given
        };
        if RAKE_CODE.contains(&name) {
            self.found.pieces.extend(value);
        } else if matches!(name, "rakelibdir" | "rakelib") {
            self.found.lists.extend(value);
        } else if matches!(name, "libdir" | "rakefile" | "directory") {
            self.found.paths.extend(value);
        }
        true
    }

    /// Reads the letters of the bundle of short options `bundle`: whether they
    /// could be placed.
    fn bundle(&mut self, bundle: &str) -> bool {
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            match letter {
                'r' => {
                    self.found.unplaced = true;
                    return false;
                }
                'e' | 'p' | 'E' | 'I' | 'R' => {
                    let value = if rest.is_empty() {
                        self.words.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    if matches!(letter, 'e' | 'p' | 'E') {
                        self.found.pieces.extend(value);
                    } else if letter == 'R' {
                        self.found.lists.extend(value);
                    } else {
                        self.found.paths.extend(value);
                    }
                    break;
                }
                'D' | 'C' | 'j' | 'f' | 'T' | 'W' => {
                    let value = if rest.is_empty() {
                        self.placed()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    if matches!(letter, 'C' | 'f') {
                        self.found.paths.extend(value);
                    }
                    break;
                }
                'g' => self.found.system = true,
                'G' => self.found.system = false,
                'A' | 'B' | 'n' | 'm' | 'N' | 'P' | 'q' | 's' | 't' | 'v' | 'V' | 'X' | 'h'
                | 'H' => {}
                _ => {
                    self.found.unplaced = true;
                    return false;
                }
            }
        }
        true
    }
}

/// Returns what `rake` runs.
///
/// `rake -e CODE` runs Ruby code. Its kin are `--execute`, `-p`,
/// `--execute-print`, `-E` and `--execute-continue`, with the code joined or
/// after `=`. The code is read as `ruby -e` reads it, but never whole: rake
/// loads its own libraries first, and `-E` goes on to the Rakefile.
///
/// Any other rake line runs the workspace's Rakefile, its own business. The
/// files, folders and libraries its options name are judged by where they are
/// (see [`rake_options`]). An option the guard cannot place, a dynamic word,
/// and a library to load (`-r`) are code it does not read.
pub(crate) fn rake(args: &[Arg]) -> Launch {
    let read = rake_options(args);
    if read.unplaced {
        return Launch::Reads(InputReader::Interpreter);
    }
    if let Some(launch) = template(args) {
        return launch;
    }
    if read.pieces.is_empty() {
        return Launch::Itself;
    }
    Launch::Inline(
        inline_code::Language::Ruby,
        inline_code::Code {
            pieces: read.pieces,
            ..inline_code::Code::default()
        },
    )
}

/// Returns the value of a `LOCATION=…` argument, the name in any case.
///
/// Windows reads the names of its variables so.
pub(super) fn location_argument(text: &str) -> Option<&str> {
    let (name, value) = text.split_once('=')?;
    name.eq_ignore_ascii_case("LOCATION").then_some(value)
}

/// Whether a word of `args` is the rake task of a template.
///
/// The task may have the arguments a task may be given (`app:template[x]`).
pub(super) fn names_template(args: &[Arg]) -> bool {
    args.iter().any(|arg| {
        arg.known().is_some_and(|text| {
            // A task by its scope (`rake:app:template`, `^app:template`).
            let task = text.split('[').next().unwrap_or(text);
            let task = task.trim_start_matches('^');
            let task = task.strip_prefix("rake:").unwrap_or(task);
            matches!(task, "app:template" | "rails:template")
        })
    })
}

/// Returns what a template task of rake or rails runs from `LOCATION`.
///
/// `rake rails:template LOCATION=URL` and `rails app:template LOCATION=URL` run
/// the template at `LOCATION`. It is a download when it is a URL, and code the
/// guard does not read otherwise.
pub(super) fn template(args: &[Arg]) -> Option<Launch> {
    if !names_template(args) {
        return None;
    }
    args.iter().find_map(|arg| {
        let location = location_argument(arg.known()?)?;
        Some(template_at(location))
    })
}

/// Returns what a template task runs when `LOCATION` comes from the environment.
///
/// `rake app:template` and `rails app:template` read `LOCATION` from the
/// environment too, when no argument gives it. They then launch the template it
/// names. A dynamic one is code the guard does not read.
pub(crate) fn template_from(args: &[Arg], location: Option<&Arg>) -> Option<Launch> {
    let location = location?;
    let given = args.iter().any(|arg| {
        arg.known()
            .is_some_and(|text| location_argument(text).is_some())
    });
    if !names_template(args) || given {
        return None;
    }
    Some(match location.known() {
        Some(text) => template_at(text),
        None => Launch::Unread(location.clone()),
    })
}

/// Returns the launch of a template at `location`.
pub(super) fn template_at(location: &str) -> Launch {
    if fetched(location) && !location.starts_with("jsr:") {
        Launch::Downloaded
    } else {
        Launch::Reads(InputReader::Interpreter)
    }
}

/// Rails' own commands, which it runs itself.
///
/// It hands anything else to rake, with its options.
pub(super) const RAILS_COMMANDS: [&str; 24] = [
    "server",
    "s",
    "generate",
    "g",
    "new",
    "test",
    "t",
    "console",
    "c",
    "runner",
    "r",
    "dbconsole",
    "db",
    "routes",
    "credentials",
    "destroy",
    "d",
    "plugin",
    "version",
    "help",
    "notes",
    "secret",
    "initializers",
    "-h",
];

/// Returns the arguments rake reads in a line of `key`.
///
/// They are its own, and those `rails` hands it for a command that is not
/// Rails' own.
pub(crate) fn rake_arguments<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    match rails_or_rake(key, args) {
        Some(Ok((RubyTask::Rake, rest))) => Some(rest),
        Some(Ok((RubyTask::Rails, rest))) if !rails_own(rest) => Some(rest),
        _ => None,
    }
}

/// Whether the first word of `rails`' arguments is a command of its own.
pub(super) fn rails_own(args: &[Arg]) -> bool {
    args.first().and_then(Arg::known).is_some_and(|word| {
        RAILS_COMMANDS.contains(&word) || word == "--version" || RAILS_NAMESPACED.contains(&word)
    })
}

/// The commands of rails of its own that stand in a namespace.
///
/// An example is `rails credentials:edit`. A namespace of rake's (`db:migrate`)
/// is rake's.
pub(super) const RAILS_NAMESPACED: [&str; 8] = [
    "credentials:edit",
    "secrets:edit",
    "credentials:show",
    "credentials:diff",
    "credentials:fetch",
    "encrypted:edit",
    "encrypted:show",
    "db:system:change",
];

/// Returns what `rails` runs.
///
/// `rails runner CODE` (`r`) and `rails console` (`c`) run Ruby, with the
/// application loaded first: code the guard does not read. The command `rails
/// new` runs the template its `-m` names, a download when it is a URL. Rails
/// hands any other command not its own to rake with its options, which are read
/// as rake's (`rails db:migrate`, `rails -e CODE`).
pub(crate) fn rails(args: &[Arg]) -> Launch {
    let first = args.first().and_then(Arg::known);
    match first {
        Some("runner" | "r" | "console" | "c" | "dbconsole" | "db") => {
            Launch::Reads(InputReader::Interpreter)
        }
        Some("new") => rails_template(args).unwrap_or(Launch::Itself),
        // `rails plugin new NAME -m TEMPLATE` runs the template too.
        Some("plugin") if args.get(1).and_then(Arg::known) == Some("new") => {
            rails_template(args).unwrap_or(Launch::Itself)
        }
        _ if rails_own(args) => Launch::Itself,
        _ => rake(args),
    }
}

/// Returns the file `rails new` (and `rails plugin new`) reads its options from.
///
/// It is named by `--rc FILE` or `--rc=FILE`. Its options may name a template
/// to run.
pub(crate) fn rails_rc(key: &str, args: &[Arg]) -> Option<Arg> {
    let Some(Ok((RubyTask::Rails, rest))) = rails_or_rake(key, args) else {
        return None;
    };
    let first = rest.first().and_then(Arg::known);
    if first != Some("new") && !(first == Some("plugin") && rest.get(1)?.known() == Some("new")) {
        return None;
    }
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => break,
            Some("--rc") => return iter.next().cloned(),
            Some(text) => {
                if let Some(joined) = text.strip_prefix("--rc=") {
                    return Some(Arg::Known(joined.to_string()));
                }
            }
            None => {}
        }
    }
    None
}

/// Returns the template `rails new` is given with `-m`, `-mURL`, `--template URL` or
/// `--template=URL`.
pub(super) fn rails_template(args: &[Arg]) -> Option<Launch> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.known()?;
        let value = if let Some(joined) = text.strip_prefix("--template=") {
            Some(joined.to_string())
        } else if let Some(joined) = text.strip_prefix("-m").filter(|rest| !rest.is_empty()) {
            Some(joined.to_string())
        } else if matches!(text, "-m" | "--template") {
            Some(iter.next()?.text().to_string())
        } else {
            None
        };
        if let Some(location) = value {
            return Some(template_at(&location));
        }
    }
    None
}
