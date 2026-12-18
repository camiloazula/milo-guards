//! The options of each interpreter, from a table per program.
//!
//! The table tells which options take a value, which give code and which load
//! files.

use super::{is_ipython, is_jruby, is_node, is_python, is_ruby, is_ts_node, loads_ruby_libraries};
use crate::unit::Arg;

/// Returns the options of the interpreter `key` that carry code to run.
///
/// They are given by letter and by long name: `perl -e`, `python3 -c`, `node
/// -p`, `php -r`.
pub(crate) fn code_options(key: &str) -> (&'static [char], &'static [&'static str]) {
    if is_python(key) {
        return (&['c'], &[]);
    }
    if is_node(key) {
        return (&['e', 'p'], &["--eval", "--print"]);
    }
    match key {
        "perl" => (&['e', 'E'], &[]),
        key if is_ruby(key) => (&['e'], &["--eval"]),
        // Neither takes code on its line: `irb` reads it from its input or
        // a file, `erb` a template.
        "irb" | "jirb" | "erb" => (&[], &[]),
        "php" => (&['r', 'R', 'F'], &[]),
        "lua" => (&['e'], &[]),
        "xonsh" => (&['c'], &[]),
        _ => (&['c', 'e'], &["--eval", "--print"]),
    }
}

/// Returns the short options of the interpreter `key` that take a plain value.
///
/// The value is neither code nor a file it reads. Such an option ends a bundle:
/// python's `-W ignore`, php's `-d foo=1`, perl's `-I lib`.
pub(crate) fn valued_options(key: &str) -> &'static [char] {
    if is_python(key) {
        return &['W', 'X', 'm', 'Q'];
    }
    match key {
        "perl" => &['I', 'M', 'm'],
        // `-X` is `JRuby`'s and `TruffleRuby`'s own option, which takes the rest
        // of its word; `CRuby`'s moves to a folder.
        key if is_jruby(key) => &['I', 'r', 'C', 'E'],
        key if is_ruby(key) => &['I', 'r', 'C', 'X', 'E'],
        "irb" | "jirb" => &['I', 'r', 'E'],
        "erb" => &['r', 'I', 'S', 'E', 'T'],
        "pry" => &['r', 'I'],
        // `-P tsconfig.json`, `-O '{…}'`, `-C ttypescript`, `-I`, `-D`.
        key if is_ts_node(key) => &['r', 'C', 'P', 'O', 'I', 'D'],
        "node" | "nodejs" | "tsx" => &['r', 'C'],
        "php" => &['c', 'd', 'z', 't', 'B', 'E', 'S', 'f'],
        "lua" => &['l'],
        // `-D NAME=VALUE` sets a variable.
        "xonsh" => &['D'],
        _ => &[],
    }
}

/// How an interpreter reads the rest of its options.
///
/// The rest are those besides the ones that carry code ([`code_options`]) and
/// the short ones that take a value ([`valued_options`]).
pub(super) struct InterpreterTable {
    /// Short options that take the rest of their word as a value.
    ///
    /// They never take the next word: perl's `-i.bak`, `-0777`, `-l`, ruby's
    /// `-W2`.
    attached: &'static [char],
    /// Long options, without their dashes, that take the next word as their
    /// value.
    ///
    /// They do so when no `=` gives them one.
    long_values: &'static [&'static str],
    /// Long options, without their dashes, that take a list of words.
    ///
    /// They take every word after them that is not an option, when no `=` gives
    /// them one. This is `argparse`'s `nargs="+"`, as in xonsh's `--rc a.xsh
    /// b.xsh`.
    long_lists: &'static [&'static str],
    /// Whether a long option may be written as a shorter start of its name.
    ///
    /// Python's `argparse` takes it so: xonsh's `--r` is `--rc`.
    abbreviated: bool,
    /// Short options of more than one letter that take the next word as a
    /// value.
    ///
    /// They are whole words, and take it when no `=` gives them one. Examples
    /// are xonsh's `-st`, and `-s`, which `argparse` takes as a shorter start
    /// of it.
    short_words: &'static [&'static str],
    /// Whether every long option is in the table or an error.
    ///
    /// That holds for python, perl, ruby, php and lua. Node also passes any
    /// option it does not know to V8, whose options with a value take the next
    /// word too.
    strict: bool,
    /// The short option that asks for code from the input after the script.
    ///
    /// Examples are `python3 -i x.py`, `node -i` and `lua -i`.
    interactive: Option<char>,
    /// The short option that names the module or script to run.
    ///
    /// A module runs in place of a script (`python3 -m pytest`). php's `-f
    /// x.php` names the script itself.
    names_script: Option<char>,
    /// The long options known to run nothing, when every other may run code.
    ///
    /// Here `ipython` reads any `--Class.trait=value` as a setting. Some run
    /// code before the script: `--InteractiveShellApp.code_to_run`,
    /// `exec_lines`, `exec_files` and `--ext`.
    harmless_long: Option<&'static [&'static str]>,
}

/// Lists `ipython`'s long options that take the next word as their value.
pub(super) const IPYTHON_VALUES: [&str; 13] = [
    "profile",
    "profile-dir",
    "ipython-dir",
    "config",
    "logfile",
    "logappend",
    "log-level",
    "colors",
    "gui",
    "pylab",
    "matplotlib",
    "autocall",
    "cache-size",
];

/// Lists `ipython`'s long options that run nothing.
///
/// They are its flags, and the ones that take a value ([`IPYTHON_VALUES`]).
pub(super) const IPYTHON_HARMLESS: [&str; 46] = [
    "help",
    "help-all",
    "version",
    "banner",
    "no-banner",
    "quick",
    "classic",
    "simple-prompt",
    "no-simple-prompt",
    "nosep",
    "pprint",
    "no-pprint",
    "color-info",
    "no-color-info",
    "autoindent",
    "no-autoindent",
    "automagic",
    "no-automagic",
    "confirm-exit",
    "no-confirm-exit",
    "term-title",
    "no-term-title",
    "quiet",
    "debug",
    "init",
    "pdb",
    "no-pdb",
    "autoedit-syntax",
    "no-autoedit-syntax",
    "tip",
    "no-tip",
    "show-config",
    "show-config-json",
    "profile",
    "profile-dir",
    "ipython-dir",
    "config",
    "logfile",
    "logappend",
    "log-level",
    "colors",
    "gui",
    "pylab",
    "matplotlib",
    "autocall",
    "cache-size",
];

/// Node's long options that take the next word as their value.
///
/// They come from its documentation (`node --help`), with those of the
/// TypeScript runners on top of it.
pub(super) const NODE_VALUES: [&str; 58] = [
    "require",
    "import",
    "loader",
    "experimental-loader",
    "conditions",
    "input-type",
    "env-file",
    "env-file-if-exists",
    "title",
    "inspect-port",
    "debug-port",
    "redirect-warnings",
    "disable-warning",
    "diagnostic-dir",
    "report-dir",
    "report-directory",
    "report-filename",
    "report-signal",
    "icu-data-dir",
    "openssl-config",
    "secure-heap",
    "secure-heap-min",
    "heapsnapshot-signal",
    "heapsnapshot-near-heap-limit",
    "cpu-prof-dir",
    "cpu-prof-name",
    "cpu-prof-interval",
    "heap-prof-dir",
    "heap-prof-name",
    "heap-prof-interval",
    "watch-path",
    "watch-kill-signal",
    "test-reporter",
    "test-reporter-destination",
    "test-name-pattern",
    "test-skip-pattern",
    "test-concurrency",
    "test-timeout",
    "test-shard",
    "unhandled-rejections",
    "trace-event-categories",
    "trace-event-file-pattern",
    "tls-cipher-list",
    "tls-keylog",
    "use-largepages",
    "max-http-header-size",
    "dns-result-order",
    "experimental-config-file",
    "localstorage-file",
    "snapshot-blob",
    "allow-fs-read",
    "allow-fs-write",
    // `tsx --tsconfig`; ts-node's own.
    "tsconfig",
    "project",
    "compiler",
    "compiler-options",
    "ignore-diagnostics",
    "scope-dir",
];

/// Returns the options table of the interpreter `key`.
#[allow(
    clippy::too_many_lines,
    reason = "a table of what each interpreter reads, one arm each"
)]
pub(super) fn table(key: &str) -> InterpreterTable {
    let plain = InterpreterTable {
        attached: &[],
        long_values: &[],
        long_lists: &[],
        abbreviated: false,
        short_words: &[],
        strict: true,
        interactive: None,
        names_script: None,
        harmless_long: None,
    };
    if is_ipython(key) {
        return InterpreterTable {
            long_values: &IPYTHON_VALUES,
            interactive: Some('i'),
            names_script: Some('m'),
            harmless_long: Some(&IPYTHON_HARMLESS),
            ..plain
        };
    }
    if is_python(key) {
        return InterpreterTable {
            long_values: &["check-hash-based-pycs"],
            interactive: Some('i'),
            names_script: Some('m'),
            ..plain
        };
    }
    if is_node(key) {
        return InterpreterTable {
            long_values: &NODE_VALUES,
            strict: false,
            interactive: Some('i'),
            ..plain
        };
    }
    match key {
        "perl" => InterpreterTable {
            attached: &['0', 'l', 'i', 'x', 'd', 'D', 'C', 'F', 'V'],
            ..plain
        },
        key if is_jruby(key) => InterpreterTable {
            attached: &['i', 'x', 'F', 'X'],
            long_values: &[
                "require",
                "enable",
                "disable",
                "encoding",
                "external-encoding",
                "internal-encoding",
                "dump",
                "backtrace-limit",
                "crash-report",
                "parser",
            ],
            ..plain
        },
        key if is_ruby(key) => InterpreterTable {
            attached: &['i', 'x', 'F'],
            long_values: &[
                "require",
                "enable",
                "disable",
                "encoding",
                "external-encoding",
                "internal-encoding",
                "dump",
                "backtrace-limit",
                "crash-report",
                "parser",
            ],
            ..plain
        },
        // irb's options that take the next word; it knows more than the
        // table, so one it does not know may take one too.
        "irb" | "jirb" => InterpreterTable {
            long_values: &["context-mode", "prompt", "prompt-mode", "back-trace-limit"],
            strict: false,
            ..plain
        },
        "erb" => InterpreterTable {
            strict: false,
            ..plain
        },
        "php" => InterpreterTable {
            long_values: &[
                "php-ini",
                "define",
                "zend-extension",
                "file",
                "rf",
                "rc",
                "re",
                "rz",
                "ri",
            ],
            names_script: Some('f'),
            ..plain
        },
        "lua" => InterpreterTable {
            interactive: Some('i'),
            ..plain
        },
        // `xonsh --rc FILE… script`, `--shell-type readline` (`-st
        // readline`): Python's `argparse` takes an option by a shorter start
        // of it, so one it does not know may still take a value.
        "xonsh" => InterpreterTable {
            long_values: &["shell-type"],
            long_lists: &["rc"],
            abbreviated: true,
            short_words: &["-st", "-s"],
            strict: false,
            interactive: Some('i'),
            ..plain
        },
        _ => InterpreterTable {
            strict: false,
            ..plain
        },
    }
}

/// What an interpreter's options say, read with its own table.
///
/// The table lists the options that take a value. The word after one is its
/// value, never the script.
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag says one thing the options show, and none follows from another"
)]
pub(crate) struct InterpreterOptions {
    /// Where the script is.
    ///
    /// It is the first word that is not an option, or the value of php's `-f`.
    /// A dynamic word there may be an option too. It is where the script is all
    /// the same.
    pub(crate) script: Option<usize>,
    /// The module python's `-m` runs in place of a script.
    ///
    /// It also gives where the module's own arguments start.
    pub(crate) module: Option<(Arg, usize)>,
    /// Whether the interpreter reads code from its input once the script has
    /// run (`-i`).
    pub(crate) interactive: bool,
    /// Whether an unknown long option stands right before the script, with no
    /// `=`.
    ///
    /// An example is `node --stack-size 100 x.js`. The table does not know the
    /// option, and it may have taken the script as its value.
    pub(crate) unsure: bool,
    /// Whether a long option that may run code stands before the script.
    ///
    /// Examples are `ipython`'s `--InteractiveShellApp.exec_lines=…` and
    /// `--ext`.
    pub(crate) runs_code: bool,
    /// The files loaded before the script, code that runs as the script does.
    ///
    /// They are the modules node and the runners built on it load (`-r`,
    /// `--require`, `--import`, `--loader`, `--experimental-loader`). They are
    /// also the files php's `-d auto_prepend_file=` and `auto_append_file=`
    /// name.
    pub(crate) preloads: Vec<Arg>,
    /// The libraries ruby's `-r` and perl's `-M` and `-m` load by name before
    /// the script.
    ///
    /// They are looked up in [`InterpreterOptions::includes`], and by ruby as a
    /// path when one starts with `./`. So `-r s` is `s.rb`, and `-MFoo::Bar` is
    /// `Foo/Bar.pm`.
    pub(crate) requires: Vec<Arg>,
    /// The folders ruby's and perl's `-I` put first where a library is
    /// looked up.
    pub(crate) includes: Vec<Arg>,
    /// Whether ruby's `-S` stands among the options.
    ///
    /// The script is then a program looked up in `PATH`, and `script` is its
    /// name.
    pub(crate) searches: bool,
    /// Whether ruby's options load code or move it: `-r`, `-I`, `-C`, `-X`,
    /// `-x` and `-i`.
    pub(crate) loads: bool,
    /// The folders ruby's `-C`, `-X` and `-x` move to.
    pub(crate) dirs: Vec<Arg>,
}

impl InterpreterOptions {
    /// Notes the value of the short option `letter` of `key`, when it matters.
    ///
    /// It matters when it loads code before the script or names where a library
    /// is looked up. The option is one that takes a value ([`valued_options`]).
    fn short_value(&mut self, key: &str, letter: char, value: Arg) {
        match (key, letter) {
            (key, 'r') if is_node(key) => self.preloads.push(value),
            (key, 'r') if loads_ruby_libraries(key) => self.requires.push(value),
            ("perl", 'M' | 'm') => self.requires.push(value),
            (key, 'I') if key == "perl" || loads_ruby_libraries(key) => self.includes.push(value),
            (key, 'C') if is_ruby(key) => self.dirs.push(value),
            (key, 'X') if is_ruby(key) && !is_jruby(key) => self.dirs.push(value),
            ("php", 'd') => self.php_setting(&value),
            _ => {}
        }
    }

    /// Reads php's `-d NAME=VALUE` for the files it runs around the script.
    ///
    /// `auto_prepend_file` and `auto_append_file` name a file php runs before
    /// and after the script.
    fn php_setting(&mut self, value: &Arg) {
        let Some((name, file)) = value.known().and_then(|text| text.split_once('=')) else {
            return;
        };
        if matches!(name.trim(), "auto_prepend_file" | "auto_append_file") {
            let file = file.trim().trim_matches(['"', '\'']);
            if !file.is_empty() {
                self.preloads.push(Arg::Known(file.to_string()));
            }
        }
    }
}

/// Reads the options of the interpreter `key`.
///
/// They are its own arguments (see [`own_args`]), up to the script, the module,
/// or the code it is given.
pub(crate) fn options(key: &str, args: &[Arg]) -> InterpreterOptions {
    let mut reading = InterpreterOptionReader::new(key, args);
    while let Some(arg) = args.get(reading.at) {
        if reading.word(arg) == Step::Stop {
            break;
        }
    }
    reading.found
}

/// Whether the options go on after a word.
#[derive(PartialEq)]
enum Step {
    Next,
    Stop,
}

/// The options of an interpreter being read, one word at a time.
struct InterpreterOptionReader<'a> {
    key: &'a str,
    args: &'a [Arg],
    /// The interpreter's own table of the options that take a value.
    table: InterpreterTable,
    /// The letters and the names of the options that give code, which end
    /// the options.
    code_short: &'static [char],
    code_long: &'static [&'static str],
    /// The letters of the short options that take a value.
    valued: &'static [char],
    node: bool,
    found: InterpreterOptions,
    /// Whether the word before is a long option the table does not know.
    unknown_before: bool,
    /// Where the word being read is.
    at: usize,
}

impl<'a> InterpreterOptionReader<'a> {
    fn new(key: &'a str, args: &'a [Arg]) -> Self {
        let (code_short, code_long) = code_options(key);
        Self {
            key,
            args,
            table: table(key),
            code_short,
            code_long,
            valued: valued_options(key),
            node: is_node(key),
            found: InterpreterOptions::default(),
            unknown_before: false,
            at: 0,
        }
    }

    /// Reads the word `arg`, at `self.at`, and moves on to the next.
    fn word(&mut self, arg: &Arg) -> Step {
        let Some(text) = arg.known() else {
            self.found.script = Some(self.at);
            return Step::Stop;
        };
        if text == "--" {
            self.found.script = self.script_after();
            return Step::Stop;
        }
        if text == "-" || self.code_long.contains(&text) {
            return Step::Stop;
        }
        if let Some(long) = text.strip_prefix("--") {
            return self.long_option(long);
        }
        if self.table.short_words.contains(&text) {
            self.unknown_before = false;
            self.at += 2;
            return Step::Next;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            self.found.script = Some(self.at);
            self.found.unsure = self.unknown_before;
            return Step::Stop;
        };
        self.unknown_before = false;
        self.short_bundle(bundle)
    }

    /// Returns the word after the one being read, when there is one.
    fn script_after(&self) -> Option<usize> {
        (self.at + 1 < self.args.len()).then_some(self.at + 1)
    }

    /// Whether the option `name` is one of `names`.
    ///
    /// It may be written as it is, or by a shorter start of it.
    fn named(&self, name: &str, names: &[&str]) -> bool {
        names.iter().any(|known| {
            *known == name
                || (self.table.abbreviated && !name.is_empty() && known.starts_with(name))
        })
    }

    /// Reads the long option `long`, the word without its `--`.
    fn long_option(&mut self, long: &str) -> Step {
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        // Node reads an underscore in an option's name as a hyphen.
        let name = if self.node {
            name.replace('_', "-")
        } else {
            name.to_string()
        };
        if self
            .code_long
            .iter()
            .any(|code| code.get(2..) == Some(name.as_str()))
        {
            return Step::Stop;
        }
        self.unknown_before = false;
        if self
            .table
            .harmless_long
            .is_some_and(|harmless| !harmless.contains(&name.as_str()))
        {
            self.found.runs_code = true;
            return Step::Stop;
        }
        if self.node && name == "interactive" {
            self.found.interactive = true;
        } else if value.is_none() && self.named(&name, self.table.long_lists) {
            self.skip_list();
        } else if value.is_none() && self.named(&name, self.table.long_values) {
            if self.long_value(&name) == Step::Stop {
                return Step::Stop;
            }
        } else if let Some(value) = value.filter(|_| self.node && preloads(&name)) {
            self.found.preloads.push(Arg::Known(value.to_string()));
        } else if let Some(value) = value.filter(|_| self.requires(&name)) {
            self.found.requires.push(Arg::Known(value.to_string()));
            self.found.loads = true;
        } else if let Some(value) = value.filter(|_| self.key == "php" && name == "define") {
            self.found.php_setting(&Arg::Known(value.to_string()));
        } else {
            self.unknown_before = value.is_none() && !self.table.strict;
        }
        self.at += 1;
        Step::Next
    }

    /// Whether the long option `name` is ruby's `--require`.
    fn requires(&self, name: &str) -> bool {
        loads_ruby_libraries(self.key) && name == "require"
    }

    /// Skips the words that a long option taking a list owns.
    ///
    /// They are every word after it that is not an option. A dynamic word may
    /// be an option, and stands where the script is.
    fn skip_list(&mut self) {
        while self
            .args
            .get(self.at + 1)
            .and_then(Arg::known)
            .is_some_and(|next| !next.starts_with('-'))
        {
            self.at += 1;
        }
    }

    /// Reads the long option `name`, which takes the next word, and skips that
    /// word.
    ///
    /// It gives `Stop` for php's `--file`, whose value is the script.
    fn long_value(&mut self, name: &str) -> Step {
        let next = self.args.get(self.at + 1);
        if self.node && preloads(name) {
            self.found.preloads.extend(next.cloned());
        }
        if self.requires(name) {
            self.found.requires.extend(next.cloned());
            self.found.loads = true;
        }
        if self.key == "php" && name == "define" {
            if let Some(next) = next {
                self.found.php_setting(next);
            }
        }
        if self.key == "php" && name == "file" {
            self.found.script = self.script_after();
            return Step::Stop;
        }
        self.at += 1;
        Step::Next
    }

    /// Reads the letters of the bundle of short options `bundle` (`-xec`).
    fn short_bundle(&mut self, bundle: &str) -> Step {
        let mut skip = 0;
        let mut next = 0;
        for (index, letter) in bundle.char_indices() {
            if index < next {
                continue;
            }
            let rest = &bundle[index + letter.len_utf8()..];
            // Ruby's `-0`, `-T`, `-W` and `-K` take digits, a level or a
            // character, and the bundle goes on.
            if is_ruby(self.key) {
                if let Some(taken) = ruby_tail(letter, rest) {
                    next = index + letter.len_utf8() + taken;
                    continue;
                }
            }
            if self.code_short.contains(&letter) {
                return Step::Stop;
            }
            if is_ruby(self.key) {
                self.ruby_letter(letter, rest);
            }
            if self.table.interactive == Some(letter) {
                self.found.interactive = true;
            }
            if self.table.names_script == Some(letter) {
                self.names_script(letter, rest);
                return Step::Stop;
            }
            if self.valued.contains(&letter) {
                skip = self.valued_letter(letter, rest);
                break;
            }
            if self.table.attached.contains(&letter) {
                break;
            }
        }
        self.at += 1 + skip;
        Step::Next
    }

    /// Notes what the ruby option `letter`, followed by `rest` in its word,
    /// loads or moves.
    fn ruby_letter(&mut self, letter: char, rest: &str) {
        let found = &mut self.found;
        match letter {
            'S' => found.searches = true,
            // `JRuby`'s `-Xname=value` is an option of its own. One with no
            // name is not placed, since it may move the folder. In
            // `TruffleRuby`, an `-X` is not known to be one or the other, so
            // none is placed.
            'X' if is_jruby(self.key) => {
                if rest.is_empty() || self.key.starts_with("truffleruby") {
                    found.loads = true;
                    found
                        .dirs
                        .push(Arg::Unknown(format!("where {} moves to", self.key)));
                }
            }
            'r' | 'I' | 'C' | 'X' | 'x' | 'i' => found.loads = true,
            _ => {}
        }
        if letter == 'x' && !rest.is_empty() {
            found.dirs.push(Arg::Known(rest.to_string()));
        }
    }

    /// Reads the short option `letter` that names the script.
    ///
    /// For python's `-m`, it names the module. `rest` follows it in its word.
    fn names_script(&mut self, letter: char, rest: &str) {
        let at = self.at;
        if rest.is_empty() {
            let next = self.script_after();
            if letter == 'm' {
                self.found.module = next.map(|next| (self.args[next].clone(), next + 1));
            } else {
                self.found.script = next;
            }
        } else if letter == 'm' {
            self.found.module = Some((Arg::Known(rest.to_string()), at + 1));
        } else {
            self.found.script = Some(at);
        }
    }

    /// Reads the short option `letter` that takes a value.
    ///
    /// The value is `rest`, which follows it in its word, or else the next
    /// word. It gives how many words it skipped.
    fn valued_letter(&mut self, letter: char, rest: &str) -> usize {
        let (value, skip) = if rest.is_empty() {
            (self.args.get(self.at + 1).cloned(), 1)
        } else {
            (Some(Arg::Known(rest.to_string())), 0)
        };
        if let Some(value) = value {
            self.found.short_value(self.key, letter, value);
        }
        skip
    }
}

/// Returns what ruby's `-0`, `-T`, `-W` and `-K` take of the rest of their word.
///
/// The answer is in bytes.
///
/// Examples are `-0777`, `-T3`, `-W2`, `-W:no-deprecated` and `-Ku`. It is
/// `None` for any other letter. The `CRuby` interpreter reads the switches
/// after them in the word, so the bundle goes on past what they take (`-We`,
/// `-0r./x`).
pub(crate) fn ruby_tail(letter: char, rest: &str) -> Option<usize> {
    let digits = || rest.bytes().take_while(u8::is_ascii_digit).count();
    match letter {
        '0' | 'T' => Some(digits()),
        'W' if rest.starts_with(':') => Some(rest.len()),
        'W' => Some(digits()),
        'K' => Some(rest.chars().next().map_or(0, char::len_utf8)),
        _ => None,
    }
}

/// Whether the bundle `bundle` of `key` holds an option that carries code.
///
/// `short` lists those options. The bundle is read up to the first option that
/// takes the rest of its word.
pub(super) fn bundle_has_code(key: &str, bundle: &str, short: &[char]) -> bool {
    let mut next = 0;
    for (index, letter) in bundle.char_indices() {
        if index < next {
            continue;
        }
        let rest = &bundle[index + letter.len_utf8()..];
        if is_ruby(key) {
            if let Some(taken) = ruby_tail(letter, rest) {
                next = index + letter.len_utf8() + taken;
                continue;
            }
        }
        if short.contains(&letter) {
            return true;
        }
        if valued_options(key).contains(&letter)
            || (is_ruby(key) && table(key).attached.contains(&letter))
        {
            return false;
        }
    }
    false
}

/// Whether node's long option `name` loads a module before the script.
pub(super) fn preloads(name: &str) -> bool {
    matches!(
        name,
        "require" | "import" | "loader" | "experimental-loader"
    )
}

/// The modules python's `-m` runs that run what they are given:
///
/// - `timeit` times code.
/// - `cProfile`, `profile` and `trace` run a script under them.
/// - `pdb` and `code` read the input.
///
/// The REPLs `asyncio`, `IPython`, `bpython` and `ptpython` read code from the
/// input as `code` does. The `xonsh` module, which is the `xonsh` shell, runs
/// its `-c` code or reads what to run from the input.
pub(super) const RUNS_GIVEN: [&str; 11] = [
    "timeit", "cProfile", "profile", "pdb", "trace", "code", "asyncio", "IPython", "bpython",
    "ptpython", "xonsh",
];
