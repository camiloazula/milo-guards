//! Which program is a shell, an interpreter or a launcher of one, by name.
//!
//! Versions and builds of a name count (`bash5`, `python3.12`, `ruby-3.3`).

use crate::unit::Arg;

/// The shells the guard tells apart.
///
/// Each reads its options and its script as it does. A name that stands for
/// another shell's (`rbash`, `posh`) is read as that shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellFamily {
    Sh,
    Bash,
    Zsh,
    Dash,
    Ksh,
    Mksh,
    Ash,
    Yash,
    Hush,
    Fish,
    Csh,
    Tcsh,
}

/// The POSIX shells, and the shell each other name is read as.
///
/// They run a script with `-c` or read one from their input. A version of
/// one (`bash5`, `zsh-5.9`, `ksh93`) is that shell. So are `rbash`, `lksh`,
/// `oksh`, `pdksh` and `posh` of the one they are made of.
const SHELLS: [(&str, ShellFamily); 17] = [
    ("sh", ShellFamily::Sh),
    ("bash", ShellFamily::Bash),
    ("rbash", ShellFamily::Bash),
    ("zsh", ShellFamily::Zsh),
    ("dash", ShellFamily::Dash),
    ("posh", ShellFamily::Dash),
    ("ksh", ShellFamily::Ksh),
    ("oksh", ShellFamily::Ksh),
    ("pdksh", ShellFamily::Ksh),
    ("mksh", ShellFamily::Mksh),
    ("lksh", ShellFamily::Mksh),
    ("ash", ShellFamily::Ash),
    ("yash", ShellFamily::Yash),
    ("hush", ShellFamily::Hush),
    ("fish", ShellFamily::Fish),
    ("csh", ShellFamily::Csh),
    ("tcsh", ShellFamily::Tcsh),
];

impl ShellFamily {
    /// Returns the shell `key` names, alone or as a version or a build of it.
    ///
    /// It is `None` for a program that is no shell (`bashtop`, `zshdb`,
    /// `fishnet`).
    pub(crate) fn of(key: &str) -> Option<Self> {
        SHELLS.iter().find_map(|(name, family)| {
            let rest = key.strip_prefix(name)?;
            named_build(rest).then_some(*family)
        })
    }
}

/// The words a build of a shell is named by after its name (`bash-static`).
pub(super) const BUILDS: [&str; 9] = [
    "static", "release", "debug", "minimal", "portable", "dynamic", "musl", "glibc", "git",
];

/// Whether `rest`, what follows a shell's name, is only a version or builds.
///
/// It may be nothing, or a version (`5`, `-5.2`, `93u+m`) and builds
/// (`-static`, `-5.2-release`), and no other word.
pub(super) fn named_build(rest: &str) -> bool {
    if rest.is_empty() {
        return true;
    }
    let attached = !rest.starts_with('-');
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    rest.split('-')
        .enumerate()
        .all(|(at, piece)| version(piece) || (!(attached && at == 0) && BUILDS.contains(&piece)))
}

/// Whether `piece` is a version.
///
/// A version is digits and dots, and at most three letters or a `+` after them
/// (`93u+m`).
pub(super) fn version(piece: &str) -> bool {
    let end = piece
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(piece.len());
    let (number, tail) = piece.split_at(end);
    number.starts_with(|c: char| c.is_ascii_digit())
        && tail.len() <= 3
        && tail.chars().all(|c| c.is_ascii_lowercase() || c == '+')
        && tail.matches('+').count() <= 1
}

/// Whether `key` is a POSIX shell (see [`ShellFamily::of`]).
pub(crate) fn is_shell(key: &str) -> bool {
    ShellFamily::of(key).is_some()
}

/// Language interpreters that read code from their input when given no script.
///
/// Besides python (and the other names of a Python, by [`is_interpreter`])
/// and node, they are:
/// - the Python launcher `py`, `pypy` and `ipython`;
/// - the TypeScript runners `tsx` and `ts-node`, which take node's options;
/// - `xonsh`, a shell whose language is Python and its own, so what it runs
///   is code the guard does not read, as another interpreter's is;
/// - Ruby's REPL `irb`;
/// - `erb`, which runs the Ruby of the template it reads;
/// - `mruby` and `mirb`, the embedded Ruby, whose code is not read as Ruby
///   (it is not `CRuby`: another standard library);
/// - `pry`, a REPL that runs the Ruby it is given (`-e`) or reads, with a
///   `.pryrc` first.
pub(crate) const INTERPRETERS: [&str; 26] = [
    "python", "python2", "python3", "py", "pyw", "pythonw", "pypy", "pypy3", "ipython", "perl",
    "ruby", "irb", "erb", "node", "nodejs", "tsx", "ts-node", "php", "lua", "bun", "deno", "xonsh",
    "mruby", "mirb", "jirb", "pry",
];

/// Whether `key` is an interpreter of [`INTERPRETERS`] or one of its other names.
///
/// The other names are:
/// - a Python of a version (`python3.12`, `pypy3.10`, `ipython3`);
/// - one for Windows that has no console (`pythonw`, `python3.12w`,
///   `pythonw3`, `pyw`);
/// - a build of another kind (`python3.13t`, `python3.12d`, `python_d`,
///   `python3-dbg`);
/// - `graalpy` and `micropython`;
/// - the other programs of ts-node (`ts-node-esm`, `ts-node-script`).
pub(crate) fn is_interpreter(key: &str) -> bool {
    INTERPRETERS.contains(&key)
        || is_ruby(key)
        || versioned_build(key, "python")
        || is_pypy(key)
        || ["ipython", "graalpy", "micropython"]
            .iter()
            .any(|name| versioned(key, name))
        || is_ts_node(key)
}

/// Whether `key` is `name` with a version and a Python's build letters.
///
/// The letters are:
/// - `w` for the one of Windows with no console;
/// - `t` for the one without the global lock;
/// - `d` for a debug build;
/// - `m` for one with `pymalloc`.
///
/// Examples are `python3.12w`, `python3.13t` and `pypy3w`. The `w` may be
/// before the version, as in the framework build of macOS (`pythonw3.12`).
/// A debug build may be named by its suffix (`python_d` of Windows,
/// `python3-dbg` of Debian). So may the Intel-only program of the
/// universal2 Python of macOS (`python3-intel64`, `python3.12-intel64`).
pub(super) fn versioned_build(key: &str, name: &str) -> bool {
    let key = key
        .strip_suffix("-dbg")
        .or_else(|| key.strip_suffix("_d"))
        .or_else(|| key.strip_suffix("-intel64"))
        .unwrap_or(key)
        .trim_end_matches(['w', 't', 'd', 'm']);
    let Some(rest) = key.strip_prefix(name) else {
        return false;
    };
    let version = rest.strip_prefix('w').unwrap_or(rest);
    version.is_empty()
        || (version.starts_with(|c: char| c.is_ascii_digit())
            && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// Whether `key` is `PyPy`, by any of its names.
///
/// The names are `pypy` of a version and build (`versioned_build`), and
/// `pypy-c`, its old program.
pub(super) fn is_pypy(key: &str) -> bool {
    key == "pypy-c" || versioned_build(key, "pypy")
}

/// Whether `key` is `name`, or `name` and a version (`python3.12`,
/// `pypy3.10`, `ipython3`).
pub(super) fn versioned(key: &str, name: &str) -> bool {
    key.strip_prefix(name).is_some_and(|version| {
        version.is_empty()
            || (version.starts_with(|c: char| c.is_ascii_digit())
                && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
    })
}

/// Whether `key` is the `gem` of `RubyGems`, a versioned one, or `jgem`.
///
/// A versioned one is `gem3.3` or `gem-3.3`. `jgem` is `JRuby`'s.
pub(crate) fn is_gem(key: &str) -> bool {
    key == "jgem" || versioned(key, "gem") || versioned(key, "gem-")
}

/// Whether `key` is `JRuby` or `TruffleRuby`, or one of a version (`jruby9.4`,
/// `jruby-9.4`, `truffleruby24`, `truffleruby-24.0`).
///
/// These read `-X` as an option of their own and not as a folder to move to.
pub(crate) fn is_jruby(key: &str) -> bool {
    ["jruby", "truffleruby"].iter().any(|name| {
        versioned(key, name)
            || key
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(|version| versioned(version, ""))
    })
}

/// Whether the interpreter `key` is `CRuby` or reads its options like it.
///
/// Such an interpreter also runs its code. They are:
///
/// - `ruby` and a `ruby` of a version (`ruby3.3`, `ruby-3.3`)
/// - `rubyw` (Windows' without a console)
/// - `jruby`, `truffleruby` and theirs of a version
pub(crate) fn is_ruby(key: &str) -> bool {
    is_jruby(key)
        || matches!(key, "rubyw" | "rvm-auto-ruby")
        || versioned(key, "ruby")
        || versioned(key, "ruby-")
}

/// Whether `key` loads Ruby libraries by `-r` and `-I`: ruby and its REPLs and
/// templates.
pub(crate) fn loads_ruby_libraries(key: &str) -> bool {
    is_ruby(key) || is_irb(key) || matches!(key, "erb" | "pry")
}

/// Whether `key` is Ruby's REPL: `irb`, and `jirb`, `JRuby`'s.
pub(crate) fn is_irb(key: &str) -> bool {
    matches!(key, "irb" | "jirb")
}

/// Whether the interpreter `key` runs Python, and reads python's options.
pub(crate) fn is_python(key: &str) -> bool {
    key.starts_with("python")
        || is_py_launcher(key)
        || is_pypy(key)
        || ["ipython", "graalpy", "micropython"]
            .iter()
            .any(|name| versioned(key, name))
}

/// Whether `key` is Windows' Python launcher, `py`, or its console-less `pyw`.
pub(crate) fn is_py_launcher(key: &str) -> bool {
    matches!(key, "py" | "pyw")
}

/// Whether the interpreter `key` is `ipython` (also `ipython3`), whose
/// own options are not python's.
pub(crate) fn is_ipython(key: &str) -> bool {
    versioned(key, "ipython")
}

/// Whether `key` is ts-node, by any of the names of its programs.
pub(crate) fn is_ts_node(key: &str) -> bool {
    matches!(
        key,
        "ts-node"
            | "ts-node-esm"
            | "ts-node-script"
            | "ts-node-cwd"
            | "ts-node-transpile-only"
            | "ts-script"
    )
}

/// Whether the interpreter `key` is node, or a TypeScript runner built on it.
///
/// Such a runner reads node's options (`tsx`, `ts-node`).
pub(crate) fn is_node(key: &str) -> bool {
    matches!(key, "node" | "nodejs" | "tsx") || is_ts_node(key)
}

/// Returns the arguments the interpreter `key` reads as its own options.
///
/// It reads all of them, but for the Python launcher `py`. Its first word may
/// pick the Python it starts (`-3`, `-3.12`, `-3.12-64`, `-V:3.12`), which
/// reads the rest. PowerShell reads `-3` as a number, a word it computes, but
/// as written it is the same word.
pub(crate) fn own_args<'a>(key: &str, args: &'a [Arg]) -> &'a [Arg] {
    match args.split_first() {
        Some((first, rest)) if is_py_launcher(key) && picks_python(first.text()) => rest,
        _ => args,
    }
}

/// Whether `text`, the first word of `py`, picks the Python it runs.
pub(super) fn picks_python(text: &str) -> bool {
    if text.starts_with("-V:") || text.starts_with("--version:") {
        return true;
    }
    text.strip_prefix('-').is_some_and(|version| {
        version.starts_with(|c: char| c.is_ascii_digit())
            && version
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
    })
}

/// Whether the Python `py` starts is Python 3.
///
/// Its first word may name Python 3 (`-3`, `-3.12`, `-V:3.12`). Otherwise it
/// starts the default its own settings name.
pub(crate) fn py_picks_three(args: &[Arg]) -> bool {
    args.first()
        .map(Arg::text)
        .filter(|text| picks_python(text))
        .is_some_and(|text| {
            text.trim_start_matches('-')
                .trim_start_matches("V:")
                .trim_start_matches("version:")
                .starts_with('3')
        })
}

/// Whether `py` is only asked to list the Pythons it knows.
///
/// Those are `-0`, `-0p`, `--list` and `--list-paths`, which run none.
pub(super) fn py_lists(args: &[Arg]) -> bool {
    matches!(
        args.first().and_then(Arg::known),
        Some("-0" | "-0p" | "--list" | "--list-paths")
    )
}
