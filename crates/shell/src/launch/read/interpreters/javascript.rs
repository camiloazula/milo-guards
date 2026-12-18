//! Reads `bun` and `deno`: their subcommands, and the code they run.
//!
//! They run code given inline, and the modules, tasks and scripts they are
//! given.

use super::{
    after_options, after_options_by, is_stdin, join, runner, runner_in, running, running_package,
    InterpreterInput, Launch, WrapperWord, DELETERS,
};
use crate::located::Source;
use crate::unit::{Arg, InputReader, Unit};
use crate::{inline_code, Shell};

/// The options of `bun` before its subcommand that take the next argument.
///
/// They are the options `bun --help` lists as `--option=<val>` that also take
/// the next word as their value. The options `-c`, `--config` and `--inspect`
/// are left out, since their value only follows `=` (`bun -c rimraf a` runs
/// `rimraf`).
///
/// This is the guard's reading of the options, and bun's own is different. Bun
/// takes the first word that does not start with a dash as its subcommand,
/// before any option reads its value (`bun -F x echo` runs `bunx echo`). The
/// function [`bun_launch`] judges that subcommand as well.
pub(crate) const BUN_VALUES: [&str; 44] = [
    "--cwd",
    "-r",
    "--preload",
    "--require",
    "--import",
    "--env-file",
    "--port",
    "-F",
    "--filter",
    "--elide-lines",
    "--shell",
    "--watch-kill-signal",
    "--cpu-prof-name",
    "--cpu-prof-dir",
    "--cpu-prof-interval",
    "--heap-prof-name",
    "--heap-prof-dir",
    "--heap-prof-interval",
    "--install",
    "--conditions",
    "--fetch-preconnect",
    "--max-http-header-size",
    "--dns-result-order",
    "--redirect-warnings",
    "--disable-warning",
    "--title",
    "--unhandled-rejections",
    "--console-depth",
    "--user-agent",
    "--cron-title",
    "--cron-period",
    "--main-fields",
    "--extension-order",
    "--tsconfig-override",
    "-d",
    "--define",
    "--drop",
    "--feature",
    "-l",
    "--loader",
    "--jsx-factory",
    "--jsx-fragment",
    "--jsx-import-source",
    "--jsx-runtime",
];

/// The options of `deno` and `deno run` that take the next argument.
///
/// They come from deno's own option definitions
/// (`libs/cli_parser/src/defs.rs`). Every one takes exactly one value. The
/// options `--reload` and `--env-file` are not among them: their value only
/// follows `=`.
pub(crate) const DENO_VALUES: [&str; 20] = [
    "-c",
    "--config",
    "--import-map",
    "--lock",
    "--cert",
    "--location",
    "--seed",
    "--ext",
    "-L",
    "--log-level",
    "--preload",
    "--import",
    "--require",
    "--conditions",
    "--min-dep-age",
    "--minimum-dependency-age",
    "--cpu-prof-dir",
    "--cpu-prof-name",
    "--cpu-prof-interval",
    "--inspect-publish-uid",
];

/// Whether `arg` is the program's own input, or a file standing for it.
pub(crate) fn reads_input(arg: &Arg) -> bool {
    arg.known().is_some_and(is_stdin)
}

/// Returns what `bun run file` and `deno run file` pass on.
///
/// It is the arguments after the `run` that follows the options (`bun --hot run
/// file`), or after deno's `watch`, which is `run --hmr`. With no `run`, it is
/// all of them.
pub(crate) fn after_run<'a>(key: &str, args: &'a [Arg]) -> &'a [Arg] {
    let (values, words): (&[&str], &[&str]) = if key == "bun" {
        (&BUN_VALUES, &["run"])
    } else {
        (&DENO_VALUES, &["run", "watch"])
    };
    match after_options(args, values) {
        Some(at) if args[at].known().is_some_and(|word| words.contains(&word)) => &args[at + 1..],
        _ => args,
    }
}

/// Whether a short word before bun's subcommand carries inline code.
///
/// It does with `-e` or `-p` with the code next or attached (`-e'code'`),
/// also in a bundle of short options (`-pe`, `-bp`). A short option that
/// takes a value ends the bundle: the rest of the word is its value
/// (`-dNODE_ENV=x`). So `-ce` takes `e` as the config file. `-c` and
/// `--config` stand out of [`BUN_VALUES`] because bun finds its subcommand
/// before it reads a value.
pub(super) fn bun_inline(text: &str) -> bool {
    let Some(bundle) = text
        .strip_prefix('-')
        .filter(|bundle| !bundle.starts_with('-'))
    else {
        return false;
    };
    for letter in bundle.chars() {
        match letter {
            'e' | 'p' => return true,
            'c' | 'r' | 'F' | 'd' | 'l' => return false,
            _ => {}
        }
    }
    false
}

/// Returns what `bun` launches.
///
/// - `-e`, `--eval`, `-p` and `--print` before the subcommand run code given
///   inline, also in a bundle (`-pe`) or with the code attached (`-e'code'`).
/// - `bun repl` and a script read from its input (`bun run -`) run code too.
/// - `bun x` is a package runner.
/// - `bun exec` runs its arguments as a shell script.
/// - A file or a subcommand is its own business.
pub(crate) fn bun(unit: &Unit, input: InterpreterInput) -> Launch {
    let evals = unit.args.iter().filter_map(Arg::known).any(bun_evals);
    // `bun run -e CODE` is `bun -e CODE`: the code is read without the
    // subcommand in front of it. Bun's `run` loads `.env` first, so the code is
    // not all bun is given.
    let mut args = unit.args.clone();
    let mut run = false;
    if let Some(first) = after_options(&args, &BUN_VALUES) {
        if args[first].known() == Some("run") {
            args.remove(first);
            run = true;
        }
    }
    let launch = match with_code("bun", &args, bun_launch(unit, input)) {
        Launch::Inline(language, code) if run => Launch::Inline(
            language,
            inline_code::Code {
                plain: false,
                ..code
            },
        ),
        launch => launch,
    };
    only_runs(unit, evals || input == InterpreterInput::Handed, launch)
}

/// Marks a `bun` or `deno` line given inline code as running code the guard
/// reads.
///
/// This holds for `bun -e CODE` and `deno eval CODE`, as it does for node and
/// python. When the arguments do not tell where the code is, the line reads
/// its input as it did. `args` are the line's, with the code where `key`
/// reads it.
pub(super) fn with_code(key: &str, args: &[Arg], launch: Launch) -> Launch {
    match (&launch, inline_code::code(key, args)) {
        (Launch::Reads(InputReader::Interpreter), Some(code)) => {
            Launch::Inline(inline_code::Language::JavaScript, code)
        }
        _ => launch,
    }
}

/// Returns the REPL of `bun repl`, `deno repl` and a bare `deno`.
///
/// It reads its input under a POSIX shell. Under cmd and PowerShell it does
/// only when it is handed one (`input`): something piped into it or a file
/// redirected onto it.
pub(super) fn repl(unit: &Unit, input: InterpreterInput) -> Launch {
    if unit.shell == Shell::Posix || input == InterpreterInput::Handed {
        Launch::Reads(InputReader::Interpreter)
    } else {
        Launch::Itself
    }
}

/// Returns what `bun` and `deno` start, as a line for cmd reads it.
///
/// cmd reads what they start as the other shells do: a package runner, a delete
/// tool, an npm specifier, `bun run name`, the shell script of `bun exec`. A
/// script read from the input is read only when the program is handed one, as
/// for any interpreter in cmd. The flag `reads` is whether it is handed one
/// (something piped into it, a file redirected onto it). It is also true when
/// the line carries a flag that runs inline code. When the code itself cannot
/// be told (a module the options load, a subcommand in between), the line still
/// runs code the guard does not read. It stays `unknown` in cmd as it is in the
/// others. Inline code is not read in cmd.
pub(super) fn only_runs(unit: &Unit, reads: bool, launch: Launch) -> Launch {
    match launch {
        Launch::Replace(_)
        | Launch::Inline(..)
        | Launch::Script(..)
        | Launch::Unread(_)
        | Launch::Encoded
        | Launch::Downloaded => launch,
        Launch::Either(first, second) => Launch::Either(
            Box::new(only_runs(unit, reads, *first)),
            Box::new(only_runs(unit, reads, *second)),
        ),
        // `bun --cwd DIR rimraf x`: what it starts in its folder is read the
        // same way.
        Launch::In(folder, shell, inner) => {
            Launch::In(folder, shell, Box::new(only_runs(unit, reads, *inner)))
        }
        _ if unit.shell != Shell::Cmd => launch,
        Launch::Reads(_) if reads => launch,
        _ => Launch::Itself,
    }
}

/// Whether the option `text` makes bun run the code that follows it.
pub(super) fn bun_evals(text: &str) -> bool {
    matches!(text, "--eval" | "--print")
        || text.starts_with("--eval=")
        || text.starts_with("--print=")
        || bun_inline(text)
}

/// Returns what `bun` runs, by the guard's options and bun's own subcommand.
///
/// The subcommand is the first word that does not start with a dash.
pub(super) fn bun_launch(unit: &Unit, input: InterpreterInput) -> Launch {
    let args = unit.args.as_slice();
    let first = after_options(args, &BUN_VALUES);
    let before = args.get(..first.unwrap_or(args.len())).unwrap_or_default();
    if before.iter().filter_map(Arg::known).any(bun_evals) {
        return Launch::Reads(InputReader::Interpreter);
    }
    let by_value = first.map_or(Launch::Itself, |at| bun_subcommand(unit, at, input));
    // Bun itself takes the first word that does not start with a dash as the
    // subcommand. It does so before any option reads its value (`bun -F x echo`
    // runs `bunx echo`, `bun --title repl` opens the REPL). The options that
    // take a value are skipped above. So when the two readings differ and bun's
    // is one that starts a program, both are judged and the riskier counts.
    let Some(plain) = after_options(args, &[]).filter(|plain| Some(*plain) != first) else {
        return by_value;
    };
    let starts_one = args[plain].known().is_some_and(|word| {
        matches!(word, "x" | "run" | "exec" | "repl") || DELETERS.contains(&word)
    });
    if !starts_one {
        return by_value;
    }
    let by_bun = bun_subcommand(unit, plain, input);
    match (by_value, by_bun) {
        (Launch::Itself, other) | (other, Launch::Itself) => other,
        // Two readings that come to the same are judged once.
        (value, bun) if value == bun => value,
        (value, bun) => Launch::Either(Box::new(value), Box::new(bun)),
    }
}

/// Returns what the subcommand of `bun` at `first` does.
pub(super) fn bun_subcommand(unit: &Unit, first: usize, input: InterpreterInput) -> Launch {
    let args = unit.args.as_slice();
    // `bun "$F"`: a dynamic script, or subcommand.
    let Some(word) = args[first].known() else {
        return Launch::Unread(args[first].clone());
    };
    match word {
        "x" => runner("bun", unit),
        "repl" => repl(unit, input),
        // `bun exec 'script'` runs a shell script (bun's own shell, which
        // reads POSIX), its options standing before the script too.
        "exec" => {
            let rest = &args[first + 1..];
            after_options(rest, &BUN_VALUES).map_or(Launch::Itself, |at| {
                let script =
                    Launch::Script(Shell::Posix, join(&rest[at..]), Source::joined(&rest[at..]));
                runner_in("bun", args, first + 1 + at, script)
            })
        }
        // `bun rimraf dir` runs the project's own delete tool by its name.
        name if DELETERS.contains(&name) => runner_in(
            "bun",
            args,
            first,
            Launch::Replace(Box::new(running(unit, "bun", first))),
        ),
        // `bun run name` runs a script of the project, a bin of it, or else any
        // program on the path (`bun run rm -rf x` deletes). So a word that is
        // no file is judged as the program.
        "run" => match args
            .get(first + 1..)
            .and_then(|rest| after_options(rest, &BUN_VALUES))
            .map(|at| first + 1 + at)
        {
            // A code flag among the options of `run` is code given inline, read
            // as `bun -e CODE` is. An example is `bun -F x run -e CODE`, also
            // with the code joined to the flag (`-e'CODE'`, `--eval=CODE`).
            at if args[first + 1..at.unwrap_or(args.len())]
                .iter()
                .filter_map(Arg::known)
                .any(bun_evals) =>
            {
                Launch::Reads(InputReader::Interpreter)
            }
            Some(at) if reads_input(&args[at]) => Launch::Reads(InputReader::Interpreter),
            Some(at) if !is_file(&args[at], unit.shell) => runner_in(
                "bun",
                args,
                at,
                Launch::Replace(Box::new(running(unit, "bun", at))),
            ),
            _ => Launch::Itself,
        },
        _ if is_stdin(word) => Launch::Reads(InputReader::Interpreter),
        _ => Launch::Itself,
    }
}

/// Whether the word `bun run` is given names a file.
///
/// It does when it has a folder in it or an extension, or on Windows a drive
/// (`./build.ts`, `src/main`, `build.ts`, `C:.ts`). A dynamic word is not known
/// to be one.
pub(super) fn is_file(arg: &Arg, shell: Shell) -> bool {
    arg.known().is_some_and(|text| {
        let drive = shell != Shell::Posix
            && matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
        text.contains(['/', '\\']) || drive || crate::path::extension(text, shell).is_some()
    })
}

/// Returns what `deno` launches.
///
/// - `deno eval` and `deno repl` run code given inline or read from the
///   input. So do `deno` alone and a script read from its input
///   (`deno run -`).
/// - `deno run npm:pkg` runs the package's program. So do `deno watch`,
///   which is `run --hmr`, and `deno` with no subcommand, whose default is
///   `run` (`deno npm:pkg`).
/// - `deno x` is a package runner.
/// - A file or another subcommand is its own business.
pub(crate) fn deno(unit: &Unit, input: InterpreterInput) -> Launch {
    only_runs(
        unit,
        input == InterpreterInput::Handed,
        with_code("deno", &unit.args, deno_launch(unit, input)),
    )
}

pub(super) fn deno_launch(unit: &Unit, input: InterpreterInput) -> Launch {
    let args = unit.args.as_slice();
    let Some(first) = after_options(args, &DENO_VALUES) else {
        if let Some(launch) = deno_loads(args) {
            return launch;
        }
        let prints = args.iter().filter_map(Arg::known).any(|text| {
            matches!(text, "--version" | "-V" | "-v" | "--help" | "-h")
                || text.starts_with("--help=")
        });
        return if prints {
            Launch::Itself
        } else {
            repl(unit, input)
        };
    };
    // `deno --preload https://… main.ts`: what deno loads first runs.
    if let Some(launch) = deno_loads(&args[..first]) {
        return launch;
    }
    let Some(word) = args[first].known() else {
        return Launch::Reads(InputReader::Interpreter);
    };
    let rest = &args[first + 1..];
    match word {
        "eval" => Launch::Reads(InputReader::Interpreter),
        "repl" => deno_loads(rest).unwrap_or_else(|| repl(unit, input)),
        "x" => runner("deno", unit),
        // `deno task --eval 'cmd'` runs its words as a line of deno's own
        // shell, which reads POSIX.
        "task" => {
            let rest = &args[first + 1..];
            match after_options(rest, &DENO_TASK_VALUES) {
                Some(at)
                    if rest[..at]
                        .iter()
                        .filter_map(Arg::known)
                        .any(|text| text == "--eval") =>
                {
                    Launch::Script(Shell::Posix, join(&rest[at..]), Source::joined(&rest[at..]))
                }
                _ => Launch::Itself,
            }
        }
        "run" | "watch" | "serve" => {
            let at = after_options_by(rest, |text, _| deno_word(text));
            if let Some(launch) = deno_loads(&rest[..at.unwrap_or(rest.len())]) {
                return launch;
            }
            at.map_or(Launch::Itself, |at| deno_target(unit, first + 1 + at))
        }
        // `deno test https://…`: every module it is given runs.
        "test" | "bench" => deno_loads(rest).unwrap_or_else(|| deno_modules(rest)),
        _ => deno_target(unit, first),
    }
}

/// The options of `deno serve`, `deno test` and `deno bench` that take a word.
///
/// They take the next word. They are besides [`DENO_VALUES`].
pub(super) const DENO_SUBCOMMAND_VALUES: [&str; 5] =
    ["--port", "--host", "--filter", "--reporter", "--junit-path"];

/// Returns what a word that starts with a dash is, among deno's module subcommands'
/// options.
///
/// Those are the subcommands that run modules.
pub(super) fn deno_word(text: &str) -> WrapperWord {
    if DENO_VALUES.contains(&text) || DENO_SUBCOMMAND_VALUES.contains(&text) {
        WrapperWord::Value
    } else {
        WrapperWord::Flag
    }
}

/// Whether the module `spec` is code given in a `data:` URL.
///
/// Deno runs it as it does a file. It is code on the line the guard does not
/// read.
pub(super) fn data_url(spec: &str) -> bool {
    spec.get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
}

/// Returns what the modules `deno test` and `deno bench` are given do.
///
/// The modules are the words that are not options, before a `--`. One deno
/// fetches is a download, and one in a `data:` URL is not read. Files are their
/// own business.
pub(super) fn deno_modules(args: &[Arg]) -> Launch {
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        if text.starts_with('-') {
            if matches!(deno_word(text), WrapperWord::Value) {
                words.next();
            }
            continue;
        }
        if fetched(text) {
            return Launch::Downloaded;
        }
        if data_url(text) {
            return Launch::Encoded;
        }
    }
    Launch::Itself
}

/// Returns what deno's options load before the script, when the line does not show it.
///
/// The options in `args` are read up to a `--`:
/// - a module that `--preload` (`--import`, `--require`) or `--eval-file`
///   names and deno fetches (`https:`, `jsr:`) is a download;
/// - an import map it fetches, which may point any import anywhere, is a
///   download too;
/// - a `data:` URL is code the guard does not read;
/// - a dynamic module is not read.
pub(super) fn deno_loads(args: &[Arg]) -> Option<Launch> {
    const LOADS: [&str; 5] = [
        "--preload",
        "--import",
        "--require",
        "--eval-file",
        "--import-map",
    ];
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let (name, value) = match text.split_once('=') {
            Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
            None => (text, None),
        };
        if !LOADS.contains(&name) {
            continue;
        }
        let Some(value) = value.or_else(|| words.next().cloned()) else {
            continue;
        };
        let map = name == "--import-map";
        let Some(value) = value.known() else {
            if map {
                continue;
            }
            return Some(Launch::Unread(value));
        };
        for spec in value.split(',') {
            if fetched(spec) {
                return Some(Launch::Downloaded);
            }
            if !map && data_url(spec) {
                return Some(Launch::Encoded);
            }
        }
    }
    None
}

/// The options of `deno task` that take the next word.
pub(super) const DENO_TASK_VALUES: [&str; 5] = ["--cwd", "-c", "--config", "-f", "--filter"];

/// Returns what `deno run` does with the script at `at`.
///
/// - Its input is read as code.
/// - An npm specifier is a package whose program runs.
/// - A script it fetches from the network (`https:`, `http:`, a `jsr:`
///   package) is a download.
/// - A dynamic script is not read.
/// - A file is its own business.
pub(super) fn deno_target(unit: &Unit, at: usize) -> Launch {
    let arg = &unit.args[at];
    match arg.known() {
        _ if reads_input(arg) => Launch::Reads(InputReader::Interpreter),
        Some(spec) if spec.starts_with("npm:") => {
            Launch::Replace(Box::new(running_package(unit, "deno", at)))
        }
        Some(spec) if fetched(spec) => Launch::Downloaded,
        // `deno run 'data:application/javascript,…'`: code on the line,
        // not read.
        Some(spec) if data_url(spec) => Launch::Encoded,
        Some(_) => Launch::Itself,
        None => Launch::Unread(arg.clone()),
    }
}

/// Whether deno fetches the module `spec` from the network.
///
/// It does for a URL of `http:` or `https:`, its scheme in any case as a URL
/// parser reads it, or a package of the `jsr:` registry.
pub(super) fn fetched(spec: &str) -> bool {
    let scheme = spec
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "jsr"))
}
