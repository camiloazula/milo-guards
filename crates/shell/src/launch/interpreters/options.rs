//! The options of each interpreter: which take a value, which give code and
//! which load files, read from a table per program.

use super::{is_ipython, is_jruby, is_node, is_python, is_ruby, is_ts_node, loads_ruby_libraries};
use crate::unit::Arg;

/// The options of the interpreter `key` that carry code to run, by letter
/// and by long name: `perl -e`, `python3 -c`, `node -p`, `php -r`.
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

/// The short options of the interpreter `key` that take a value which is
/// neither code nor a file it reads, and so end a bundle: python's `-W
/// ignore`, php's `-d foo=1`, perl's `-I lib`.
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

/// How an interpreter reads its options, besides the ones that carry code
/// ([`code_options`]) and the short ones that take a value
/// ([`valued_options`]).
pub(super) struct Table {
    /// Short options that take the rest of their word as a value, and never
    /// the next word: perl's `-i.bak`, `-0777`, `-l`, ruby's `-W2`.
    attached: &'static [char],
    /// Long options, without their dashes, that take the next word as their
    /// value when no `=` gives it one.
    long_values: &'static [&'static str],
    /// Long options, without their dashes, that take every word after them
    /// that is not an option when no `=` gives them one (`argparse`'s
    /// `nargs="+"`: xonsh's `--rc a.xsh b.xsh`).
    long_lists: &'static [&'static str],
    /// Whether a long option may be written as a shorter start of its name,
    /// as Python's `argparse` takes it (xonsh's `--r` is `--rc`).
    abbreviated: bool,
    /// Short options of more than one letter, as whole words, that take the
    /// next word as their value when no `=` gives them one (xonsh's `-st`,
    /// and `-s`, which `argparse` takes as a shorter start of it).
    short_words: &'static [&'static str],
    /// Whether every long option is in the table or an error: python, perl,
    /// ruby, php and lua. Node also passes any option it does not know to V8,
    /// whose options with a value take the next word too.
    strict: bool,
    /// The short option that asks for code from the input once the script
    /// has run (`python3 -i x.py`, `node -i`, `lua -i`).
    interactive: Option<char>,
    /// The short option that names the module to run in place of a script
    /// (`python3 -m pytest`), or the script itself (php's `-f x.php`).
    names_script: Option<char>,
    /// The long options known to run nothing, when every other may run code:
    /// `ipython` reads any `--Class.trait=value` as a setting, and
    /// `--InteractiveShellApp.code_to_run`, `exec_lines`, `exec_files` and
    /// `--ext` run code before the script.
    harmless_long: Option<&'static [&'static str]>,
}

/// `ipython`'s long options that take the next word as their value.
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

/// `ipython`'s long options that run nothing: its flags, and the ones that
/// take a value ([`IPYTHON_VALUES`]).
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

/// Node's long options that take the next word as their value, from its
/// documentation (`node --help`), with those of the TypeScript runners on
/// top of it.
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

/// The options table of the interpreter `key`.
pub(super) fn table(key: &str) -> Table {
    let plain = Table {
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
        return Table {
            long_values: &IPYTHON_VALUES,
            interactive: Some('i'),
            names_script: Some('m'),
            harmless_long: Some(&IPYTHON_HARMLESS),
            ..plain
        };
    }
    if is_python(key) {
        return Table {
            long_values: &["check-hash-based-pycs"],
            interactive: Some('i'),
            names_script: Some('m'),
            ..plain
        };
    }
    if is_node(key) {
        return Table {
            long_values: &NODE_VALUES,
            strict: false,
            interactive: Some('i'),
            ..plain
        };
    }
    match key {
        "perl" => Table {
            attached: &['0', 'l', 'i', 'x', 'd', 'D', 'C', 'F', 'V'],
            ..plain
        },
        key if is_jruby(key) => Table {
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
        key if is_ruby(key) => Table {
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
        "irb" | "jirb" => Table {
            long_values: &["context-mode", "prompt", "prompt-mode", "back-trace-limit"],
            strict: false,
            ..plain
        },
        "erb" => Table {
            strict: false,
            ..plain
        },
        "php" => Table {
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
        "lua" => Table {
            interactive: Some('i'),
            ..plain
        },
        // `xonsh --rc FILE… script`, `--shell-type readline` (`-st
        // readline`): Python's `argparse` takes an option by a shorter start
        // of it, so one it does not know may still take a value.
        "xonsh" => Table {
            long_values: &["shell-type"],
            long_lists: &["rc"],
            abbreviated: true,
            short_words: &["-st", "-s"],
            strict: false,
            interactive: Some('i'),
            ..plain
        },
        _ => Table {
            strict: false,
            ..plain
        },
    }
}

/// What an interpreter's options say, read with its own table of the
/// options that take a value: the word after one is its value, never the
/// script.
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag says one thing the options show, and none follows from another"
)]
pub(crate) struct Options {
    /// Where the script is: the first word that is not an option, or the
    /// value of php's `-f`. A word only known when it runs there may be an
    /// option too; it is where the script is all the same.
    pub(crate) script: Option<usize>,
    /// The module python's `-m` runs in place of a script, and where its
    /// own arguments start.
    pub(crate) module: Option<(Arg, usize)>,
    /// Whether the interpreter reads code from its input once the script has
    /// run (`-i`).
    pub(crate) interactive: bool,
    /// Whether a long option the table does not know stands right before the
    /// script, with no `=` (`node --stack-size 100 x.js`): it may have taken
    /// the script as its value.
    pub(crate) unsure: bool,
    /// Whether a long option the interpreter may run code by stands before
    /// the script (`ipython`'s `--InteractiveShellApp.exec_lines=…`, `--ext`).
    pub(crate) runs_code: bool,
    /// The files loaded before the script, code that runs as the script
    /// does: the modules node and the runners built on it load (`-r`,
    /// `--require`, `--import`, `--loader`, `--experimental-loader`), and the
    /// files php's `-d auto_prepend_file=` and `auto_append_file=` name.
    pub(crate) preloads: Vec<Arg>,
    /// The libraries ruby's `-r` and perl's `-M` and `-m` load by name
    /// before the script, looked up in [`Options::includes`] (and as a path
    /// by ruby, when one starts with `./`): `-r s` is `s.rb`, `-MFoo::Bar`
    /// is `Foo/Bar.pm`.
    pub(crate) requires: Vec<Arg>,
    /// The folders ruby's and perl's `-I` put first where a library is
    /// looked up.
    pub(crate) includes: Vec<Arg>,
    /// Whether ruby's `-S` stands among the options: the script is then a
    /// program looked up in `PATH`, which `script` is the name of.
    pub(crate) searches: bool,
    /// Whether ruby's options load code or move it: `-r`, `-I`, `-C`, `-X`,
    /// `-x` and `-i`.
    pub(crate) loads: bool,
    /// The folders ruby's `-C`, `-X` and `-x` move to.
    pub(crate) dirs: Vec<Arg>,
}

impl Options {
    /// Note the value of the short option `letter` of `key` (one that takes
    /// a value, [`valued_options`]) when it loads code before the script or
    /// names where a library is looked up.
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

    /// php's `-d NAME=VALUE`: `auto_prepend_file` and `auto_append_file`
    /// name a file php runs before and after the script.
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

/// Read the options of the interpreter `key`, its own arguments (see
/// [`own_args`]), up to the script, the module, or the code it is given.
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(crate) fn options(key: &str, args: &[Arg]) -> Options {
    let (code_short, code_long) = code_options(key);
    let valued = valued_options(key);
    let table = table(key);
    let node = is_node(key);
    let mut found = Options::default();
    // Whether the word before is a long option the table does not know.
    let mut unknown_before = false;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            found.script = Some(at);
            break;
        };
        if text == "--" {
            found.script = (at + 1 < args.len()).then_some(at + 1);
            break;
        }
        if text == "-" || code_long.contains(&text) {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            // Node reads an underscore in an option's name as a hyphen.
            let name = if node {
                name.replace('_', "-")
            } else {
                name.to_string()
            };
            if code_long
                .iter()
                .any(|code| code.get(2..) == Some(name.as_str()))
            {
                break;
            }
            unknown_before = false;
            // The option `name` is, as written or by a shorter start of it.
            let named = |names: &[&str]| {
                names.iter().any(|known| {
                    *known == name
                        || (table.abbreviated && !name.is_empty() && known.starts_with(&name))
                })
            };
            if table
                .harmless_long
                .is_some_and(|harmless| !harmless.contains(&name.as_str()))
            {
                found.runs_code = true;
                return found;
            }
            if node && name == "interactive" {
                found.interactive = true;
            } else if value.is_none() && named(table.long_lists) {
                // Every word after it that is not an option is its value; a
                // word only known when it runs may be an option, and stands
                // where the script is.
                while args
                    .get(at + 1)
                    .and_then(Arg::known)
                    .is_some_and(|next| !next.starts_with('-'))
                {
                    at += 1;
                }
            } else if value.is_none() && named(table.long_values) {
                if node && preloads(&name) {
                    found.preloads.extend(args.get(at + 1).cloned());
                }
                if loads_ruby_libraries(key) && name == "require" {
                    found.requires.extend(args.get(at + 1).cloned());
                    found.loads = true;
                }
                if key == "php" && name == "define" {
                    if let Some(next) = args.get(at + 1) {
                        found.php_setting(next);
                    }
                }
                if key == "php" && name == "file" {
                    found.script = (at + 1 < args.len()).then_some(at + 1);
                    break;
                }
                at += 1;
            } else if let (true, Some(value)) = (node && preloads(&name), value) {
                found.preloads.push(Arg::Known(value.to_string()));
            } else if let (true, Some(value)) =
                (loads_ruby_libraries(key) && name == "require", value)
            {
                found.requires.push(Arg::Known(value.to_string()));
                found.loads = true;
            } else if let (true, Some(value)) = (key == "php" && name == "define", value) {
                found.php_setting(&Arg::Known(value.to_string()));
            } else {
                unknown_before = value.is_none() && !table.strict;
            }
            at += 1;
            continue;
        }
        if table.short_words.contains(&text) {
            unknown_before = false;
            at += 2;
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            found.script = Some(at);
            found.unsure = unknown_before;
            break;
        };
        unknown_before = false;
        let mut skip = 0;
        let mut next = 0;
        for (index, letter) in bundle.char_indices() {
            if index < next {
                continue;
            }
            let rest = &bundle[index + letter.len_utf8()..];
            // Ruby's `-0`, `-T`, `-W` and `-K` take digits, a level or a
            // character, and the bundle goes on.
            if is_ruby(key) {
                if let Some(taken) = ruby_tail(letter, rest) {
                    next = index + letter.len_utf8() + taken;
                    continue;
                }
            }
            if code_short.contains(&letter) {
                return found;
            }
            if is_ruby(key) {
                match letter {
                    'S' => found.searches = true,
                    // `JRuby`'s `-Xname=value` is an option of its own; one
                    // with no name is not placed: it may move the folder.
                    // `TruffleRuby`'s is not known to be one or the other,
                    // so no `-X` of it is placed.
                    'X' if is_jruby(key) => {
                        if rest.is_empty() || key.starts_with("truffleruby") {
                            found.loads = true;
                            found
                                .dirs
                                .push(Arg::Unknown(format!("where {key} moves to")));
                        }
                    }
                    'r' | 'I' | 'C' | 'X' | 'x' | 'i' => found.loads = true,
                    _ => {}
                }
                if letter == 'x' && !rest.is_empty() {
                    found.dirs.push(Arg::Known(rest.to_string()));
                }
            }
            if table.interactive == Some(letter) {
                found.interactive = true;
            }
            if table.names_script == Some(letter) {
                if rest.is_empty() {
                    let next = (at + 1 < args.len()).then_some(at + 1);
                    if letter == 'm' {
                        found.module = next.map(|next| (args[next].clone(), next + 1));
                    } else {
                        found.script = next;
                    }
                } else if letter == 'm' {
                    found.module = Some((Arg::Known(rest.to_string()), at + 1));
                } else {
                    found.script = Some(at);
                }
                return found;
            }
            if valued.contains(&letter) {
                let value = if rest.is_empty() {
                    skip = 1;
                    args.get(at + 1).cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                if let Some(value) = value {
                    found.short_value(key, letter, value);
                }
                break;
            }
            if table.attached.contains(&letter) {
                break;
            }
        }
        at += 1 + skip;
    }
    found
}

/// What ruby's `-0`, `-T`, `-W` and `-K` take of the rest of their word
/// (`-0777`, `-T3`, `-W2`, `-W:no-deprecated`, `-Ku`), in bytes: `None` for
/// any other letter. `CRuby` reads the switches after them in the word, so
/// the bundle goes on past what they take (`-We`, `-0r./x`).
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

/// Whether the bundle of short options `bundle` of `key` holds one that
/// carries code (`short`), up to the first that takes the rest of its word.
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

/// The modules python's `-m` runs that run what they are given: the code
/// `timeit` times, the script `cProfile`, `profile` and `trace` run under
/// them, and the input `pdb` and `code` read.
/// The REPLs `asyncio`, `IPython`, `bpython` and `ptpython` read code from
/// the input as `code` does, and `xonsh`, the shell `xonsh` is, runs its
/// `-c` code or reads what to run from the input.
pub(super) const RUNS_GIVEN: [&str; 11] = [
    "timeit", "cProfile", "profile", "pdb", "trace", "code", "asyncio", "IPython", "bpython",
    "ptpython", "xonsh",
];
