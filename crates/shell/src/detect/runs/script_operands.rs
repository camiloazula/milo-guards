//! Which file a shell or an interpreter runs as its script.
//!
//! The script is the first operand after the options and their values. A
//! shell's `-c` command line may also start a script by its path.

use std::borrow::Cow;

use crate::launch::{
    after_run, cluster, fish_codes, is_shell, long_option, options, own_args, single_dash,
    uv_script, Dashed, FishCodes, ShellFamily, BUN_VALUES, DENO_VALUES,
};
use crate::unit::Arg;
use crate::Shell;

/// Returns the script a shell or interpreter runs from a file.
///
/// It is its first operand after its options and their values. It is `None` for
/// a module (`python -m`).
pub(super) fn script_operands<'a>(key: &str, args: &'a [Arg], shell: Shell) -> Vec<Cow<'a, Arg>> {
    if is_shell(key) {
        return shell_scripts(key, args);
    }
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args);
    }
    script_operand(key, args, shell).into_iter().collect()
}

/// Returns the script an interpreter runs, or a shell's.
///
/// A shell's is read by the reading that takes no word for a letter it does not
/// know (see [`shell_scripts`]).
pub(in crate::detect) fn script_operand<'a>(
    key: &str,
    args: &'a [Arg],
    shell: Shell,
) -> Option<Cow<'a, Arg>> {
    if matches!(key, "source" | ".") {
        return crate::launch::sourced(args).into_iter().next();
    }
    // `uv run file.py` runs Python on the file.
    if key == "uv" {
        return uv_script(args, shell).map(Cow::Borrowed);
    }
    if is_shell(key) {
        return shell_scripts(key, args).into_iter().next();
    }
    // `bun run file` and `deno run file` run the file after the subcommand,
    // which may stand after options (`bun --hot run file`).
    let values: &[&str] = match key {
        "bun" => &BUN_VALUES,
        "deno" => &DENO_VALUES,
        // An interpreter's script is read with its own table of options.
        _ => {
            let args = own_args(key, args);
            return options(key, args).script.map(|at| Cow::Borrowed(&args[at]));
        }
    };
    let args = after_run(key, args);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-m") => return None,
            Some("--") => return iter.next().map(Cow::Borrowed),
            Some(text) if values.contains(&text) => {
                iter.next();
            }
            Some(text) if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) => {}
            _ => return Some(Cow::Borrowed(arg)),
        }
    }
    None
}

/// Returns the script a POSIX shell runs from a file, or a `-c` path's program.
///
/// That program is what a `-c` string runs when the string is a path (`bash -c
/// /opt/x.sh`). It is the first operand after the options. A shell given `-c`
/// runs the string, and one given `-s` runs what it reads from its input, not a
/// file. The words a cluster of flags takes are the shell's (see [`cluster`]).
/// fish runs each command it is given.
fn shell_scripts<'a>(key: &str, args: &'a [Arg]) -> Vec<Cow<'a, Arg>> {
    if ShellFamily::of(key) == Some(ShellFamily::Fish) {
        let FishCodes {
            codes, commands, ..
        } = fish_codes(args);
        if !codes.is_empty() {
            let mut scripts: Vec<Cow<'a, Arg>> = codes
                .iter()
                .filter_map(|(code, _)| code.known().and_then(command_program))
                .map(|program| Cow::Owned(Arg::Known(program)))
                .collect();
            // With no `-c`, fish runs what it is handed besides.
            if commands == 0 {
                scripts.extend(shell_script(key, args));
            }
            return scripts;
        }
    }
    shell_script(key, args).into_iter().collect()
}

fn shell_script<'a>(key: &str, args: &'a [Arg]) -> Option<Cow<'a, Arg>> {
    let (mut command, mut input) = (false, false);
    // Whether every word so far is a long option (see `dashed_options`).
    let mut leading = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let long_text;
        let dashed = match arg.known() {
            Some(text) if leading => single_dash(key, text),
            _ => Dashed::No,
        };
        let text = match (arg.known(), dashed) {
            (_, Dashed::Long(long)) => {
                long_text = long;
                Some(long_text.as_str())
            }
            // The word may be a flag or an option: no script is named.
            (_, Dashed::Either) => return None,
            (text, Dashed::No) => text,
        };
        leading &= text.is_some_and(|text| text.starts_with("--"));
        let operand = match text {
            Some("--") => iter.next(),
            Some(text) if text.starts_with("--") => {
                if long_option(key, text).skip {
                    iter.next();
                }
                continue;
            }
            Some(text) if text.len() > 1 && (text.starts_with('-') || text.starts_with('+')) => {
                let flags = cluster(key, text);
                command |= text[1..].contains('c');
                input |= text[1..].contains('s');
                for _ in 0..flags.taken {
                    iter.next();
                }
                continue;
            }
            _ => Some(arg),
        };
        let operand = operand?;
        return if input {
            None
        } else if command {
            // The string runs as a command line: a program it starts by a
            // path is a script outside the workspace as one it is given is.
            operand
                .known()
                .and_then(command_program)
                .map(|program| Cow::Owned(Arg::Known(program)))
        } else {
            Some(Cow::Borrowed(operand))
        };
    }
    None
}

/// Returns the program the command line `text` starts, unquoted, when it is a path.
///
/// It is the first word after any variable assignments and after any words that
/// start another command (`exec`, `command`, `nohup`).
fn command_program(text: &str) -> Option<String> {
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        let first = rest.chars().next()?;
        let (word, after) = if matches!(first, '"' | '\'') {
            let inner = &rest[1..];
            let end = inner.find(first)?;
            (inner[..end].to_string(), &inner[end + 1..])
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..end].to_string(), &rest[end..])
        };
        let assignment = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        });
        if assignment
            || matches!(
                word.as_str(),
                "exec" | "command" | "builtin" | "nohup" | "time"
            )
        {
            rest = after;
            continue;
        }
        return word.contains('/').then_some(word);
    }
}
