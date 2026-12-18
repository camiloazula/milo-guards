//! Which programs start a shell, and so run the file that `BASH_ENV` or `ENV`
//! names.
//!
//! It also decides whether a line may change which program a name runs.

use crate::shell_startup;
use crate::unit::Unit;
use crate::Shell;

/// Returns whether a POSIX `sh` may be interactive.
///
/// Only an interactive `sh` runs the file `ENV` names. An `sh` is interactive
/// when given `-i`. It is also interactive when given no `-c`, no script, and
/// no file or text as input (`sh`, `sh -s`). It then reads commands from a
/// terminal.
pub(super) fn interactive(unit: &Unit) -> bool {
    let mut command = false;
    let mut operand = false;
    let mut args = unit.args.iter();
    while let Some(arg) = args.next() {
        let Some(text) = arg.known() else {
            operand = true;
            break;
        };
        if text == "--" || text == "-" {
            operand |= args.next().is_some();
            break;
        }
        let Some(letters) = text.strip_prefix(['-', '+']) else {
            operand = true;
            break;
        };
        if text.starts_with('-') && letters.contains('i') {
            return true;
        }
        command |= text.starts_with('-') && letters.contains('c');
        // `-o posix` takes the next word.
        if letters.contains('o') {
            args.next();
        }
    }
    !command && !operand && unit.stdin.is_none()
}

/// Programs that start no shell, whatever they are given.
///
/// They read, list, compare, copy or remove files and print what they find.
/// So a `BASH_ENV` or `ENV` file is not run for them either. Only these count,
/// named by a bare name in a POSIX shell. They must be started directly or
/// through a wrapper of [`EXEC_WRAPPERS`], not `env`, which may set `PATH`.
/// A path names another program, which may be a script.
///
/// Not here:
/// - a program that runs another one it is given (`sort
///   --compress-program`, `rg --pre`, `split --filter`, `find`, `xargs`);
/// - one that runs code it is pointed at or that a project holds (`make`,
///   `cargo`, `git` and its hooks);
/// - a pager or editor (`less`);
/// - a program some systems ship as a script (`egrep`, `zcat`, `ldd`,
///   `which`).
const STARTS_NO_SHELL: [&str; 44] = [
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "cut",
    "paste",
    "tr",
    "uniq",
    "nl",
    "rev",
    "tac",
    "comm",
    "cmp",
    "diff",
    "grep",
    "mkdir",
    "rmdir",
    "touch",
    "cp",
    "mv",
    "rm",
    "ln",
    "chmod",
    "stat",
    "du",
    "df",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "date",
    "whoami",
    "id",
    "uname",
    "sleep",
    "tee",
    "seq",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "od",
    "jq",
    "mktemp",
];

/// Wrappers that start the program they wrap directly, never through a
/// shell, whatever their options.
const EXEC_WRAPPERS: [&str; 7] = [
    "command", "exec", "nohup", "nice", "timeout", "time", "stdbuf",
];

/// The extensions Windows runs a program by when its name has none.
pub(super) const WINDOWS_EXTENSIONS: [&str; 4] = [".bat", ".cmd", ".com", ".exe"];

/// Returns whether setting `name` leaves a program that starts no shell as it is.
///
/// `BASH_ENV` and `ENV` leave it, since only a shell reads them. So does a
/// variable that sets a language or a display ([`crate::effect::harmless`]).
/// Any other variable may change which program a bare name runs (`PATH`). It
/// may also load code into the program it runs (`LD_PRELOAD`,
/// `LD_LIBRARY_PATH`, `DYLD_INSERT_LIBRARIES`), and that code may start a bash.
pub(super) fn leaves_programs(name: &str) -> bool {
    ["BASH_ENV", shell_startup::SH_ENV]
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
        || crate::effect::harmless(name)
}

/// Returns whether `unit` may change which program a bare name runs, or what it loads.
///
/// Two kinds of unit do: `hash`, and a declaration with a word that may set a
/// variable [`leaves_programs`] does not take. Such a word has a name that is
/// not plain as the word reads (`export "$v=./bin"`), or names another
/// variable (`command export PATH=./bin`). A plain name alone (`export PATH`)
/// sets nothing.
pub(super) fn respells(unit: &Unit) -> bool {
    let plain = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    match unit.key().as_deref() {
        Some("hash") => true,
        Some("export" | "declare" | "typeset" | "local" | "readonly") => {
            unit.args.iter().any(|arg| {
                let text = arg.text();
                if text.starts_with(['-', '+']) {
                    return false;
                }
                match text.split_once('=') {
                    Some((name, _)) => {
                        let name = name.strip_suffix('+').unwrap_or(name);
                        !plain(name) || !leaves_programs(name)
                    }
                    None => !plain(text),
                }
            })
        }
        _ => false,
    }
}

/// Returns whether `unit` runs a program that starts no shell ([`STARTS_NO_SHELL`]).
///
/// It must be in a POSIX shell and named by a bare name. It may be run
/// directly or through wrappers that start it directly ([`EXEC_WRAPPERS`]).
/// The line must not change which program the name runs (see
/// [`super::Checker::may_change_programs`]).
pub(super) fn starts_no_shell(unit: &Unit) -> bool {
    unit.shell == Shell::Posix
        && unit
            .wrappers
            .iter()
            .all(|wrapper| EXEC_WRAPPERS.contains(&wrapper.as_str()))
        && unit
            .program
            .known()
            .is_some_and(|program| STARTS_NO_SHELL.contains(&program))
}
