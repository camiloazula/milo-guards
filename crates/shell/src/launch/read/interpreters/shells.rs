//! What a POSIX shell, csh and `trap` run.
//!
//! Each runs a `-c` script, a script file or its input. The options in front of
//! the script are read too.

use std::borrow::Cow;

use super::{bash_long, cluster, fish, is_stdin, long_option, Launch, ShellFamily};
use crate::located::Source;
use crate::unit::{Arg, InputReader};
use crate::Shell;

/// Returns a POSIX shell.
///
/// - `-c` runs its first operand.
/// - A script file is its own business.
/// - `--version` and `--help` print.
/// - With none of them, it reads commands from its input.
///
/// A letter or a long option the shell's table does not know is not guessed at:
/// the line is unknown. Nor is one that means one thing in one shell of that
/// name and another in another (`sh -O`).
pub(crate) fn shell(key: &str, args: &[Arg], line: Shell) -> Launch {
    match ShellFamily::of(key) {
        Some(ShellFamily::Fish) => fish(key, args).unwrap_or_else(|| generic(key, args)),
        Some(ShellFamily::Csh | ShellFamily::Tcsh) => csh(key, args, line),
        _ => generic(key, args),
    }
}

/// How bash reads a word with one dash and a long option's name (`-rcfile`).
///
/// The word is `text`. Bash reads it as the option, which it takes. An `sh` may
/// be bash, or may read the same word as a cluster of flags.
pub(crate) enum Dashed {
    /// A cluster of flags, or no long option of the shell.
    No,
    /// The long option, spelled with two dashes.
    Long(String),
    /// Either of them: the line is unknown.
    Either,
}

pub(crate) fn single_dash(key: &str, text: &str) -> Dashed {
    let family = ShellFamily::of(key);
    let named = text
        .strip_prefix('-')
        .filter(|name| !name.starts_with('-') && bash_long(name));
    match (family, named) {
        (Some(ShellFamily::Bash), Some(_)) => Dashed::Long(format!("-{text}")),
        (Some(ShellFamily::Sh), Some(_)) => Dashed::Either,
        _ => Dashed::No,
    }
}

/// Returns the words of `args` the shell `key` reads as one-dash long options.
///
/// An example is `-rcfile`. Those are the words among the ones that start its
/// arguments while each is a long option. Any other `-word` is a cluster of
/// flags.
pub(crate) fn dashed_options(key: &str, args: &[Arg]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(text) = args.get(at).and_then(Arg::known) {
        let long = if text.starts_with("--") {
            text.to_string()
        } else if let Dashed::Long(long) = single_dash(key, text) {
            found.push(at);
            long
        } else {
            break;
        };
        if text == "--" || !long_option(key, &long).known {
            break;
        }
        at += 1 + usize::from(long_option(key, &long).skip);
    }
    found
}

pub(super) fn generic(key: &str, args: &[Arg]) -> Launch {
    generic_script(key, args, &mut None)
}

/// Reads a shell as [`generic`] does, and puts the script it is given in
/// `script`.
///
/// The script is the word after its options.
pub(super) fn generic_script(key: &str, args: &[Arg], script: &mut Option<Arg>) -> Launch {
    let mut flags = ShellFlags::default();
    // Whether every word so far is a long option. Bash reads one with a single
    // dash only in the run of them that starts its arguments. It reads any
    // other `-word` as a cluster of flags.
    let mut leading = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            return Launch::Script(Shell::Posix, arg.clone(), Source::arg(arg));
        };
        let Some(spelled) = spelled(key, text, leading) else {
            return Launch::Unread(arg.clone());
        };
        let text = spelled.as_ref();
        leading &= text.starts_with("--");
        match text {
            "--" => break,
            // `bash --version` prints and runs nothing.
            "--version" | "--help" if !flags.command && !flags.stdin => return Launch::Itself,
            "-" => {
                flags.stdin = true;
                break;
            }
            text if text.starts_with("--") => {
                let long = long_option(key, text);
                if !long.known {
                    return Launch::Unread(arg.clone());
                }
                if long.skip {
                    iter.next();
                }
            }
            text if (text.starts_with('-') || text.starts_with('+')) && text.len() > 1 => {
                let options = cluster(key, text);
                if options.unknown {
                    return Launch::Unread(arg.clone());
                }
                if text[1..].contains('c') {
                    flags.command = true;
                }
                if text[1..].contains('s') {
                    flags.stdin = true;
                }
                for _ in 0..options.taken {
                    iter.next();
                }
            }
            _ => return script_launch(arg, flags, script),
        }
    }
    match (flags.command, iter.next()) {
        (true, None) => Launch::Itself,
        (_, Some(operand)) => script_launch(operand, flags, script),
        (false, None) => Launch::Reads(InputReader::Shell),
    }
}

/// Returns a shell's command-line word, spelled with two dashes if it is a long option.
///
/// It is spelled so when it is a long option with one dash (`-norc`), in the
/// `leading` run of them.
///
/// It is `None` when it may be either that or a cluster of flags.
fn spelled<'t>(key: &str, text: &'t str, leading: bool) -> Option<Cow<'t, str>> {
    if !leading {
        return Some(Cow::Borrowed(text));
    }
    match single_dash(key, text) {
        Dashed::No => Some(Cow::Borrowed(text)),
        Dashed::Long(long) => Some(Cow::Owned(long)),
        Dashed::Either => None,
    }
}

/// What a POSIX shell is told so far by its options.
#[derive(Clone, Copy, Default)]
struct ShellFlags {
    /// A `-c` was read: the first word after the options is the command.
    command: bool,
    /// The shell reads its commands from its input (`-s` or `-`).
    stdin: bool,
}

/// Returns what a shell does with the first word after its options, `operand`.
///
/// After a `-c` it is the command. Otherwise it is the script, which goes in
/// `script`, unless the shell reads its input (`-s`, `-`, `/dev/stdin`). A
/// dynamic script is judged as a command.
fn script_launch(operand: &Arg, flags: ShellFlags, script: &mut Option<Arg>) -> Launch {
    match operand {
        _ if flags.command => Launch::Script(Shell::Posix, operand.clone(), Source::arg(operand)),
        Arg::Known(text) if !flags.stdin && !is_stdin(text) => {
            *script = Some(operand.clone());
            Launch::Itself
        }
        operand if !flags.stdin && operand.known().is_none() => {
            Launch::Script(Shell::Posix, operand.clone(), Source::arg(operand))
        }
        _ => Launch::Reads(InputReader::Shell),
    }
}

/// Returns the line of csh or tcsh with a word it cannot read.
///
/// The commands already read come first, and they are judged still.
pub(super) fn unknown_after(mut codes: Vec<Arg>, word: Arg) -> Launch {
    if codes.is_empty() {
        return Launch::Unread(word);
    }
    // A dynamic command makes the line unknown already.
    if codes.iter().all(|code| code.known().is_some()) {
        codes.push(Arg::Unknown(word.text().to_string()));
    }
    Launch::Commands {
        shell: Shell::Posix,
        commands: codes,
        moves: false,
    }
}

/// Reads what csh and tcsh run.
///
/// - The word after `-c` is the command, whatever it is, and each later `-c`
///   has one more.
/// - The other words after it are what the command is given, except one that
///   may split into several words.
/// - Without a command, the first word that is no option is the script, or the
///   input when it names it (`/dev/stdin`).
///
/// The options end at the script, at `--`, and after `-b`. A word that starts
/// like an option after `-c` is not guessed at. A word that may be several when
/// the `line`'s shell expands it may be options (see
/// [`crate::unit::may_split`]). So may a wildcard a POSIX shell expands into
/// the names it matches.
pub(super) fn csh(key: &str, args: &[Arg], line: Shell) -> Launch {
    let mut codes: Vec<Arg> = Vec::new();
    let mut flags = CshFlags {
        command: false,
        stdin: false,
        options: true,
    };
    let mut operand = false;
    // `--` has been read: the next word is the script, `-` its input.
    let mut ended = false;
    // A dynamic word after the command is an argument of it. That is unless a
    // word follows it, which it may have made an option.
    let mut pending: Option<Arg> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(word) = pending.take() {
            return unknown_after(codes, word);
        }
        let Some(text) = arg.known() else {
            if codes.is_empty() && !flags.command {
                return Launch::Script(Shell::Posix, arg.clone(), Source::arg(arg));
            }
            // One that may split into several words may hold a `-c` and its
            // command, at the end of the line too.
            if crate::unit::may_split(arg, line) {
                return unknown_after(codes, arg.clone());
            }
            pending = Some(arg.clone());
            continue;
        };
        if flags.options && text == "--" {
            flags.options = false;
            ended = true;
            continue;
        }
        let step = if !flags.options || !text.starts_with('-') || text == "-" {
            csh_operand(arg, text, line, &codes, &mut flags, ended)
        } else {
            csh_option(key, arg, text, &mut iter, &mut codes, &mut flags)
        };
        match step {
            CshStep::Next => {}
            CshStep::Operand => operand = true,
            CshStep::Stop => break,
            CshStep::Unknown(word) => return unknown_after(codes, word),
            CshStep::Launch(launch) => return launch,
        }
    }
    csh_launch(codes, &flags, operand)
}

/// What csh and tcsh are told so far by their options.
struct CshFlags {
    /// A `-c` was read: the words after it are commands.
    command: bool,
    /// The commands come from the input (`-s`, `-t`, `-i`, or `-`).
    stdin: bool,
    /// The options have not ended yet.
    options: bool,
}

/// What [`csh`] does after reading a word or a cluster of options.
enum CshStep {
    /// Go on to the next word.
    Next,
    /// Go on to the next word: this one was an operand.
    Operand,
    /// Stop reading: no command follows.
    Stop,
    /// A word that is not guessed at: what follows is not known.
    Unknown(Arg),
    /// What the shell runs is known before the rest of its words.
    Launch(Launch),
}

/// Reads a word of csh's that is not an option.
///
/// The word is `arg`, written `text`. It is an operand, a script, or the `-`
/// that reads the input.
///
/// The flag `ended` says that a `--` came just before it.
fn csh_operand(
    arg: &Arg,
    text: &str,
    line: Shell,
    codes: &[Arg],
    flags: &mut CshFlags,
    ended: bool,
) -> CshStep {
    if text == "-" && (flags.options || ended) {
        flags.stdin = true;
        return CshStep::Stop;
    }
    if codes.is_empty() && !flags.command {
        return CshStep::Launch(if flags.stdin || is_stdin(text) {
            Launch::Reads(InputReader::Shell)
        } else {
            Launch::Itself
        });
    }
    // The names a wildcard matches may be options.
    if flags.options && line == Shell::Posix && !codes.is_empty() && crate::unit::pattern(text) {
        return CshStep::Unknown(arg.clone());
    }
    CshStep::Operand
}

/// Reads an option of csh's, `text` (the word `arg`).
///
/// It is a long option or a cluster of short ones (see [`csh_cluster`]).
fn csh_option(
    key: &str,
    arg: &Arg,
    text: &str,
    iter: &mut std::slice::Iter<'_, Arg>,
    codes: &mut Vec<Arg>,
    flags: &mut CshFlags,
) -> CshStep {
    match text {
        "--version" | "--help" if codes.is_empty() && !flags.command && !flags.stdin => {
            CshStep::Launch(Launch::Itself)
        }
        text if text.starts_with("--") && !long_option(key, text).known => {
            CshStep::Unknown(arg.clone())
        }
        text if text.starts_with("--") => CshStep::Next,
        text => csh_cluster(key, arg, text, iter, codes, flags),
    }
}

/// Reads one cluster of csh's short options, `text` (the word `arg`).
///
/// A command after `-c` is taken from `iter`.
fn csh_cluster(
    key: &str,
    arg: &Arg,
    text: &str,
    iter: &mut std::slice::Iter<'_, Arg>,
    codes: &mut Vec<Arg>,
    flags: &mut CshFlags,
) -> CshStep {
    if cluster(key, text).unknown {
        return CshStep::Unknown(arg.clone());
    }
    // `-s`, `-t` and `-i` read the commands from the input, and
    // the words after them are only arguments.
    if text[1..].contains(['s', 't', 'i']) {
        flags.stdin = true;
    }
    // `-b` ends the options: what follows is the script.
    if text[1..].contains('b') {
        flags.options = false;
    }
    if text[1..].contains('c') {
        flags.command = true;
        let Some(code) = iter.next() else {
            return CshStep::Stop;
        };
        if code
            .known()
            .is_some_and(|word| word.starts_with(['-', '+']))
        {
            return CshStep::Unknown(code.clone());
        }
        codes.push(code.clone());
    }
    CshStep::Next
}

/// Returns what csh runs once its words are read.
///
/// It runs its `codes`, the script, or itself. It reads the commands from its
/// input when `flags` say so, or when no `operand` was read.
fn csh_launch(mut codes: Vec<Arg>, flags: &CshFlags, operand: bool) -> Launch {
    let reads_input = flags.stdin || !operand;
    match codes.len() {
        0 if flags.command => Launch::Itself,
        0 if reads_input => Launch::Reads(InputReader::Shell),
        0 => Launch::Itself,
        1 => {
            let code = codes.remove(0);
            let source = Source::arg(&code);
            Launch::Script(Shell::Posix, code, source)
        }
        _ => Launch::Commands {
            shell: Shell::Posix,
            commands: codes,
            moves: false,
        },
    }
}

/// Reads `trap ACTION SIGNAL…`, whose action is a script that runs later in
/// this shell.
///
/// None of these runs anything:
///
/// - `trap -p` and `trap -l` print
/// - `trap - SIGNAL` puts the default back
/// - `trap '' SIGNAL` ignores the signal
pub(crate) fn trap(args: &[Arg]) -> Launch {
    match trap_operands(args) {
        None => Launch::Itself,
        Some((action, _)) => Launch::Script(Shell::Posix, action.clone(), Source::arg(action)),
    }
}

/// Returns the action of a `trap` and its signals, when the command sets one.
pub(super) fn trap_operands(args: &[Arg]) -> Option<(&Arg, &[Arg])> {
    let mut rest = args;
    if let Some(Arg::Known(first)) = rest.first() {
        if first == "--" {
            rest = &rest[1..];
        } else if first.len() > 1
            && first.starts_with('-')
            && first[1..]
                .chars()
                .all(|letter| matches!(letter, 'p' | 'l' | 'P'))
        {
            return None;
        }
    }
    match rest.split_first() {
        Some((Arg::Known(action), _)) if action == "-" => None,
        Some((action, signals)) => Some((action, signals)),
        None => None,
    }
}

/// Whether a subshell may copy the trap.
///
/// zsh copies `ERR` (`ZERR`) and `DEBUG`. bash copies `ERR` with `set -E`, and
/// `DEBUG` and `RETURN` with `set -T`, also in `$(…)`. Then it runs from where
/// a subshell has moved to as well. A signal the guard does not know, or a
/// dynamic one, counts as one that is. `EXIT` and the ordinary signals are
/// reset in a subshell.
pub(crate) fn trap_inherited(args: &[Arg]) -> bool {
    let Some((_, signals)) = trap_operands(args) else {
        return false;
    };
    if signals.is_empty() {
        return true;
    }
    signals.iter().any(|signal| {
        let Some(name) = signal.known() else {
            return true;
        };
        let upper = name.to_ascii_uppercase();
        let name = upper.strip_prefix("SIG").unwrap_or(&upper);
        let real = name == "EXIT"
            || name.chars().all(|c| c.is_ascii_digit()) && !name.is_empty()
            || [
                "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "IOT", "BUS", "FPE", "KILL", "USR1",
                "SEGV", "USR2", "PIPE", "ALRM", "TERM", "STKFLT", "CHLD", "CLD", "CONT", "STOP",
                "TSTP", "TTIN", "TTOU", "URG", "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "IO",
                "POLL", "PWR", "SYS", "EMT", "INFO", "LOST", "THR", "LIBRT",
            ]
            .contains(&name)
            || name.starts_with("RTMIN")
            || name.starts_with("RTMAX");
        !real
    })
}
