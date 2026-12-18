//! Options that run a command or name a file, for six tools.
//!
//! The tools are `git`, `cargo`, `sort`, `less`, `fd` and `rg`.

use super::{git_global, git_long, read_value, shell_word, values_of, CommandValueKind, Launch};
use crate::unit;
use crate::unit::{Arg, Unit};

/// Returns the commands git's own subcommands are told to run by their options.
///
/// - `rebase -x CMD` (`--exec`);
/// - `bisect run CMD ARGS…`;
/// - `grep -O[CMD]` (`--open-files-in-pager`);
/// - `difftool -x CMD` (`--extcmd`);
/// - `clone -u CMD`, and the `--upload-pack` (also `--exec`) of `fetch`,
///   `pull`, `ls-remote` and `archive`;
/// - `push`'s and `send-pack`'s `--receive-pack` (also `--exec`);
/// - `send-email`'s `--sendmail-cmd`, `--to-cmd`, `--cc-cmd` and
///   `--header-cmd`, and a `--smtp-server` that is a program's path.
///
/// git runs each through a shell. A long option may be any prefix of its
/// name.
pub(super) fn git_options(args: &[Arg]) -> Vec<Arg> {
    let global = git_global(args);
    let Some(sub) = args.get(global.at).and_then(Arg::known) else {
        return Vec::new();
    };
    let rest = args.get(global.at + 1..).unwrap_or_default();
    let long = |names: &'static [&'static str]| {
        move |text: &str| names.iter().any(|name| git_long(text, name))
    };
    match sub {
        "rebase" => values_of(
            rest,
            Some('x'),
            long(&["exec"]),
            "sX",
            &["onto", "strategy", "strategy-option"],
        ),
        "difftool" => values_of(
            rest,
            Some('x'),
            long(&["extcmd"]),
            "t",
            &["tool", "rotate-to", "skip-to"],
        ),
        "grep" => git_grep_pager(rest),
        "clone" => values_of(
            rest,
            Some('u'),
            long(&["upload-pack"]),
            "obcj",
            &["origin", "branch", "config", "jobs", "reference", "depth"],
        ),
        "fetch" | "pull" | "ls-remote" | "archive" => values_of(
            rest,
            None,
            long(&["upload-pack", "exec"]),
            "j",
            &["jobs", "depth", "remote", "format", "prefix", "output"],
        ),
        "push" | "send-pack" => {
            values_of(rest, None, long(&["receive-pack", "exec"]), "o", &["repo"])
        }
        "send-email" => {
            let mut commands = values_of(
                rest,
                None,
                long(&["sendmail-cmd", "to-cmd", "cc-cmd", "header-cmd"]),
                "",
                &[],
            );
            commands.extend(
                values_of(rest, None, long(&["smtp-server"]), "", &[])
                    .into_iter()
                    .filter(|server| server.known().is_none_or(|text| text.starts_with('/')))
                    .map(|server| read_value(&server, CommandValueKind::Program)),
            );
            commands
        }
        "bisect" => bisect_run(rest).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The short options of `git grep` that take a value.
///
/// They are `-e PATTERN`, `-f FILE`, the lines of context, and `-m`, the most
/// matches a file gives.
pub(super) const GREP_VALUED: &str = "ABCefm";

/// The long options of `git grep` that take their value as the next word.
pub(super) const GREP_LONG_VALUED: [&str; 7] = [
    "after-context",
    "before-context",
    "context",
    "max-depth",
    "max-count",
    "threads",
    "parent-basename",
];

/// Returns the commands `git grep -O` and `--open-files-in-pager` give.
///
/// They take their command only joined to them. Alone, they run the pager.
/// git reads options up to the first word that is not one. It skips the
/// value of one that takes the next word (`-e -Oless` searches for
/// `-Oless`). `(` and `)` are options of it, written with no dash.
pub(super) fn git_grep_pager(rest: &[Arg]) -> Vec<Arg> {
    let mut commands = Vec::new();
    // Whether the word is the value of the option before it.
    let mut value = false;
    for arg in rest {
        if value {
            value = false;
            continue;
        }
        let Some(text) = arg.known() else {
            commands.extend(unit::unknown_joined(arg, |name| {
                git_long(name, "open-files-in-pager")
            }));
            commands.extend(unit::unknown_attached(arg, |c| c == 'O', GREP_VALUED));
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            match long.split_once('=') {
                Some((name, command)) if git_long(&format!("--{name}"), "open-files-in-pager") => {
                    commands.push(Arg::Known(command.to_string()));
                }
                Some(_) => {}
                None => value = GREP_LONG_VALUED.iter().any(|name| git_long(text, name)),
            }
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            for (index, letter) in bundle.char_indices() {
                let attached = &bundle[index + letter.len_utf8()..];
                if letter == 'O' {
                    if !attached.is_empty() {
                        commands.push(Arg::Known(attached.to_string()));
                    }
                    break;
                }
                if GREP_VALUED.contains(letter) {
                    value = attached.is_empty();
                    break;
                }
            }
        } else if !matches!(text, "(" | ")") {
            break;
        }
    }
    commands
}

/// Returns the command `git bisect run CMD ARGS…` runs at each step.
///
/// The first word is a shell line, as written. The others are handed to it
/// as words, as git runs it (`sh -c 'CMD "$@"' CMD ARGS…`), so each is read
/// quoted.
pub(super) fn bisect_run(rest: &[Arg]) -> Option<Arg> {
    let (first, words) = match rest {
        [run, first, words @ ..] if run.known() == Some("run") => (first, words),
        _ => return None,
    };
    let mut line = first.text().to_string();
    for word in words {
        line.push(' ');
        match word.known() {
            Some(text) => {
                line.push('\'');
                line.push_str(&text.replace('\'', r"'\''"));
                line.push('\'');
            }
            None => line.push_str(word.text()),
        }
    }
    Some(
        if first.known().is_some() && words.iter().all(|word| word.known().is_some()) {
            Arg::Known(line)
        } else {
            Arg::Unknown(line)
        },
    )
}

/// Returns the program GNU `sort --compress-program=PROG` compresses its temporary files with.
///
/// The option may also be any prefix of the name that no other option starts
/// (`--co`), with its value as the next word. The `sort` program runs it by its
/// name with no shell. But the value is read as a command line, as `tar -I`
/// reads its own. So a value with spaces (`'rm -rf ~'`) is the command it says.
pub(super) fn sort_options(args: &[Arg]) -> Vec<Arg> {
    values_of(
        args,
        None,
        |text| {
            text.strip_prefix("--")
                .is_some_and(|name| name.len() > 1 && "compress-program".starts_with(name))
        },
        "kotST",
        &[
            "key",
            "output",
            "field-separator",
            "buffer-size",
            "temporary-directory",
            "parallel",
            "batch-size",
            "files0-from",
            "sort",
            "random-source",
        ],
    )
    .iter()
    .map(|program| read_value(program, CommandValueKind::Line))
    .collect()
}

/// Returns the command line of a program cargo runs, with the words cargo gives it.
///
/// Those words (`$CARGO_ARGS`) are dynamic.
pub(super) fn with_cargo_arguments(line: Arg) -> Arg {
    match line {
        Arg::Known(text) => Arg::Known(format!("{text} \"$CARGO_ARGS\"")),
        other => other,
    }
}

/// Returns what a setting of cargo's `--config KEY=VALUE` runs, by its key.
///
/// - One program ([`CommandValueKind::Program`]): the compiler and the
///   programs that wrap it, the documentation tool and the browser it opens,
///   the linker of a target.
/// - A command line or the words of one: the runner of a target and the
///   credential providers.
pub(super) fn cargo_setting(key: &str) -> Option<CommandValueKind> {
    let key: String = key
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | ' '))
        .collect();
    match key.as_str() {
        "build.rustc-wrapper"
        | "build.rustc-workspace-wrapper"
        | "build.rustc"
        | "build.rustdoc"
        | "doc.browser" => Some(CommandValueKind::Program),
        "registry.credential-provider" | "registry.global-credential-providers" => {
            Some(CommandValueKind::Line)
        }
        key if key.starts_with("target.") && key.ends_with(".runner") => {
            Some(CommandValueKind::Line)
        }
        key if key.starts_with("target.") && key.ends_with(".linker") => {
            Some(CommandValueKind::Program)
        }
        key if key.starts_with("registries.") && key.ends_with(".credential-provider") => {
            Some(CommandValueKind::Line)
        }
        key if key.starts_with("credential-alias.") => Some(CommandValueKind::Line),
        _ => None,
    }
}

/// Returns the words of a TOML value of a setting that names a program.
///
/// A string (basic or literal, or the bare word cargo accepts) is one word. An
/// array of strings is each of its elements.
pub(super) fn toml_words(value: &str) -> Vec<String> {
    let value = value.trim();
    let unquote = |text: &str| -> String {
        let text = text.trim();
        if let Some(inner) = text
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        {
            inner.replace("\\\"", "\"").replace("\\\\", "\\")
        } else if let Some(inner) = text
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
        {
            inner.to_string()
        } else {
            text.to_string()
        }
    };
    let Some(inner) = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return vec![unquote(value)];
    };
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for c in inner.chars() {
        match (quote, c) {
            (Some(open), c) if c == open => {
                quote = None;
                word.push(c);
            }
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.push(c);
            }
            (None, ',') => words.push(unquote(&std::mem::take(&mut word))),
            (None, c) => word.push(c),
        }
    }
    if !word.trim().is_empty() {
        words.push(unquote(&word));
    }
    words
}

/// Returns the programs `cargo --config KEY=VALUE` runs, read as the setting
/// is.
///
/// Each is a command line that runs it with what cargo gives it (`$CARGO_ARGS`,
/// which is dynamic). A dynamic setting (`--config "$C"`) may be any of them.
pub(super) fn cargo_options(args: &[Arg]) -> Vec<Arg> {
    let mut found = Vec::new();
    for setting in values_of(args, None, |text| text == "--config", "CZ", &["--color"]) {
        let Some(text) = setting.known() else {
            // Its key written out and not one of those is no program.
            let source = setting.text().trim_matches(['"', '\'']);
            let key = source.split('=').next().unwrap_or(source);
            if source.contains('=')
                && !key.contains(['$', '`', '%', '!'])
                && cargo_setting(key).is_none()
            {
                continue;
            }
            found.push(Arg::Unknown(setting.text().to_string()));
            continue;
        };
        let Some((key, value)) = text.split_once('=') else {
            continue;
        };
        let Some(kind) = cargo_setting(key) else {
            continue;
        };
        let words = toml_words(value);
        let mut line: Vec<String> = match (kind, words.as_slice()) {
            (_, []) => continue,
            // A runner or a provider given as a string is a command line.
            (CommandValueKind::Line, [one]) if !value.trim_start().starts_with('[') => {
                vec![one.clone()]
            }
            (_, words) => words.iter().map(|word| shell_word(word)).collect(),
        };
        if line.iter().all(|word| word.trim().is_empty()) {
            continue;
        }
        if kind == CommandValueKind::Program && words.len() == 1 {
            line = vec![shell_word(&words[0])];
        }
        found.push(with_cargo_arguments(Arg::Known(line.join(" "))));
    }
    found
}

/// Returns a file that `cargo --config` is given for its settings.
///
/// It is one that is no `KEY=VALUE`: a file of settings the guard does not
/// read.
pub(crate) fn cargo_config_file(key: &str, args: &[Arg]) -> Option<Arg> {
    if key != "cargo" {
        return None;
    }
    values_of(args, None, |text| text == "--config", "CZ", &["--color"])
        .into_iter()
        .find(|setting| setting.known().is_some_and(|text| !text.contains('=')))
}

/// Returns the shell commands `less` is given to run when it starts.
///
/// They are `+!CMD` (also `++!CMD`, and after other commands, `+G!CMD`), and
/// `+|mCMD`, which pipes to `CMD`.
pub(super) fn less_options(args: &[Arg]) -> Vec<Arg> {
    let mut commands = Vec::new();
    for arg in args {
        let Some(text) = arg.known() else {
            if arg.text().starts_with('+') {
                commands.push(arg.clone());
            }
            continue;
        };
        if text == "--" {
            break;
        }
        let Some(command) = text.strip_prefix('+') else {
            continue;
        };
        let command = command.trim_start_matches('+');
        // `+G!cmd`: the commands before a `!` run first, then the shell.
        if let Some((_, line)) = command.split_once('!') {
            commands.push(Arg::Known(line.to_string()));
        } else if let Some(marked) = command.strip_prefix('|') {
            let mut chars = marked.chars();
            chars.next();
            commands.push(Arg::Known(chars.as_str().to_string()));
        }
    }
    commands
}

/// Returns what `fd` (Debian's `fdfind`) does.
///
/// It reads. With `-x CMD…` (`--exec`) it runs the command for each path it
/// finds, and with `-X CMD…` (`--exec-batch`) once with them all. The command
/// is the words after the option up to a `;`. fd starts it itself, with no
/// shell. Each placeholder in it (`{}`, `{/}`, `{//}`, `{.}`, `{/.}`) is a
/// dynamic path. They are put after the words when none is written. Both are
/// judged: fd itself, and the command.
pub(crate) fn fd(unit: &Unit, key: &str) -> Launch {
    let args = &unit.args;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let first = if let Some(text) = arg.known() {
            if text == "--" {
                break;
            }
            match text {
                "--exec" | "--exec-batch" => None,
                _ => match text
                    .strip_prefix("--exec=")
                    .or_else(|| text.strip_prefix("--exec-batch="))
                {
                    Some(first) => Some(Arg::Known(first.to_string())),
                    None => match fd_bundle(text) {
                        Some(attached) => {
                            (!attached.is_empty()).then(|| Arg::Known(attached.to_string()))
                        }
                        None => continue,
                    },
                },
            }
        } else {
            // `--exec=$X` and `-x$X`: the command's first word is dynamic.
            match fd_unknown(arg) {
                Some(first) => Some(first),
                None => continue,
            }
        };
        let end = args[at..]
            .iter()
            .position(|word| word.known() == Some(";"))
            .map_or(args.len(), |end| at + end);
        let mut words: Vec<Arg> = first
            .into_iter()
            .chain(args[at..end].iter().cloned())
            .collect();
        if words.is_empty() {
            return Launch::Itself;
        }
        place_paths(&mut words);
        let mut run = super::super::wrappers::running(unit, key, 0);
        let mut words = words.into_iter();
        run.program = words.next().unwrap_or(Arg::Unknown(String::new()));
        run.args = words.collect();
        return Launch::Either(
            Box::new(Launch::Itself),
            Box::new(Launch::Replace(Box::new(run))),
        );
    }
    Launch::Itself
}

/// Marks each placeholder among the `words` of fd's command as a dynamic path.
///
/// It puts one after them when none is written.
fn place_paths(words: &mut Vec<Arg>) {
    let mut placed = false;
    for word in words.iter_mut() {
        if word
            .known()
            .is_some_and(|text| PLACEHOLDERS.contains(&text))
        {
            placed = true;
            *word = Arg::Unknown(word.text().to_string());
        }
    }
    if !placed {
        words.push(Arg::Unknown("{}".to_string()));
    }
}

/// fd's short options that take a value.
pub(super) const FD_VALUED: &str = "dteEcjSoC";

/// Returns the first word of the command that `fd --exec=$X` or `-x$X` gives.
///
/// This holds when the option is attached to a dynamic word. `-Hx$X` and
/// `-x=$X` count too.
pub(super) fn fd_unknown(arg: &Arg) -> Option<Arg> {
    unit::unknown_joined(arg, |name| matches!(name, "--exec" | "--exec-batch")).or_else(|| {
        let attached = unit::unknown_attached(arg, |c| matches!(c, 'x' | 'X'), FD_VALUED)?;
        let text = attached.text();
        Some(Arg::Unknown(
            text.strip_prefix('=').unwrap_or(text).to_string(),
        ))
    })
}

/// Returns what fd's bundle of short options holds for `-x` or `-X`.
///
/// It is read as clap reads it.
///
/// Examples are `-Hx`, `-HIxrm` and `-X=rm`. `None` when it holds neither
/// before a letter that takes a value of its own (`-dx` gives `-d` the value
/// `x`). Otherwise, the command's first word when it is attached, after an
/// optional `=`, and an empty text when none is.
pub(super) fn fd_bundle(text: &str) -> Option<&str> {
    let bundle = text
        .strip_prefix('-')
        .filter(|rest| !rest.starts_with('-'))?;
    for (at, letter) in bundle.char_indices() {
        if letter == 'x' || letter == 'X' {
            let rest = &bundle[at + 1..];
            let rest = rest.strip_prefix('=').unwrap_or(rest);
            return Some(rest);
        }
        if FD_VALUED.contains(letter) {
            return None;
        }
    }
    None
}

/// The placeholders of `fd -x` for the path it found.
pub(super) const PLACEHOLDERS: [&str; 5] = ["{}", "{/}", "{//}", "{.}", "{/.}"];

/// Returns the programs `rg` runs.
///
/// They are `--pre PROG`, the preprocessor it hands each file to, and
/// `--hostname-bin PROG`, which prints the host's name.
pub(super) fn rg_options(args: &[Arg]) -> Vec<Arg> {
    values_of(
        args,
        None,
        |text| matches!(text, "--pre" | "--hostname-bin"),
        "ABCdEefgjMmrtT",
        &[
            "after-context",
            "before-context",
            "context",
            "encoding",
            "regexp",
            "file",
            "glob",
            "iglob",
            "threads",
            "max-columns",
            "max-count",
            "replace",
            "type",
            "type-not",
            "pre-glob",
            "type-add",
            "type-clear",
            "sort",
            "sortr",
            "colors",
            "color",
            "path-separator",
            "max-depth",
            "max-filesize",
            "ignore-file",
            "field-match-separator",
            "field-context-separator",
            "context-separator",
            "dfa-size-limit",
            "regex-size-limit",
            "engine",
            "hyperlink-format",
        ],
    )
    .iter()
    .map(|program| read_value(program, CommandValueKind::Program))
    .collect()
}
