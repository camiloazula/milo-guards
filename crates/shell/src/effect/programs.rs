//! The effect of a POSIX, PowerShell or cmd program by its name and options.
//!
//! It covers its writers, `find` and `git`.

use super::operands::inert;
use crate::arg::dashed;

use super::{gnu, guarded, OptionKind, TOOLS, WRITERS};
use crate::launch::FIND_VALUED;
use crate::unit::{has_flag, Arg, Unit};

/// Returns the table for a POSIX shell.
#[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
pub(super) fn posix(key: &str, unit: &Unit) -> OptionKind {
    let args = unit.args.as_slice();
    match key {
        // No flag of these writes or runs anything.
        "ls" | "cat" | "head" | "tail" | "wc" | "stat" | "pwd" | "echo" | "grep" | "egrep"
        | "fgrep" | "diff" | "du" | "df" | "which" | "realpath" | "basename" | "dirname"
        | "true" | "false" | "test" | "[" => OptionKind::Reads,
        // A `pushd` that moves is read by `moves_to`; one that does not
        // (`-n`) only changes the stack of folders.
        "pushd" => OptionKind::Reads,
        // `printf -v NAME` sets a variable.
        "printf" => match args.first().map(Arg::known) {
            Some(Some(first)) if first.starts_with("-v") => OptionKind::Unknown,
            Some(None) => OptionKind::Unknown,
            _ => OptionKind::Reads,
        },
        // GNU `sort`, `file` and `less` take any unambiguous prefix of a long
        // option. So only the long options named here read (see
        // [`abbreviated`]). For `sort`, `-o`/`--output` writes and
        // `--compress-program` runs a program.
        "sort" => gnu(
            args,
            &['o'],
            &[
                "reverse",
                "unique",
                "numeric-sort",
                "general-numeric-sort",
                "human-numeric-sort",
                "version-sort",
                "month-sort",
                "ignore-case",
                "ignore-leading-blanks",
                "dictionary-order",
                "stable",
                "check",
                "key",
                "field-separator",
            ],
            &["output"],
        ),
        // `file -C` compiles a magic file.
        "file" => gnu(
            args,
            &['C'],
            &[
                "brief",
                "mime",
                "mime-type",
                "mime-encoding",
                "dereference",
                "no-dereference",
                "keep-going",
            ],
            &["compile"],
        ),
        // `-o` and `-O` log what is read to a file, an argument that starts
        // with `+` is a command (`+!rm x`), and `-k` reads a lesskey file.
        "less" => {
            let command = args
                .iter()
                .any(|arg| arg.known().is_some_and(|text| text.starts_with('+')));
            // `-k` names a lesskey file, whose `#env` section can set
            // `LESSOPEN`.
            let command = command || has_flag(args, Some('k'), None);
            match gnu(
                args,
                &['o', 'O'],
                &[
                    "quit-if-one-screen",
                    "RAW-CONTROL-CHARS",
                    "chop-long-lines",
                    "LINE-NUMBERS",
                    "line-numbers",
                    "ignore-case",
                    "IGNORE-CASE",
                    "no-init",
                    "quit-at-eof",
                    "hilite-search",
                ],
                &["log-file"],
            ) {
                OptionKind::Reads if command => OptionKind::Unknown,
                other => other,
            }
        }
        // `--pre` and `--hostname-bin` run a program; `-z` runs a
        // decompressor.
        "rg" => guarded(
            args,
            &[],
            &[
                (Some('z'), Some("search-zip")),
                (None, Some("pre")),
                (None, Some("hostname-bin")),
            ],
        ),
        // A prefix of `--exec` or `--exec-batch` is read as one too, in case
        // the program takes abbreviations.
        "fd" => {
            let abbreviated = args.iter().filter_map(Arg::known).any(|text| {
                let name = text
                    .strip_prefix("--")
                    .and_then(|long| long.split('=').next())
                    .unwrap_or_default();
                !name.is_empty() && ("exec".starts_with(name) || "exec-batch".starts_with(name))
            });
            if abbreviated {
                OptionKind::Unknown
            } else {
                guarded(
                    args,
                    &[],
                    &[(Some('x'), Some("exec")), (Some('X'), Some("exec-batch"))],
                )
            }
        }
        "find" => find(args),
        "git" => git(args),
        key if WRITERS.contains(&key) || TOOLS.contains(&key) => OptionKind::Changes,
        _ => OptionKind::Unknown,
    }
}

/// Returns the effect of `find`'s actions that write.
///
/// What `-exec` and `-ok` run are units of their own. A dynamic argument could
/// be `-delete`. It is not when it is the quoted value of a test that takes one
/// (`-name "$p"`).
pub(super) fn find(args: &[Arg]) -> OptionKind {
    const WRITES: [&str; 5] = ["-delete", "-fprint", "-fprint0", "-fprintf", "-fls"];
    if args
        .iter()
        .filter_map(Arg::known)
        .any(|text| WRITES.contains(&text))
    {
        return OptionKind::Changes;
    }
    // The start points are read from a file, which the guard never sees.
    if args.iter().any(|arg| arg.known() == Some("-files0-from")) {
        return OptionKind::Unknown;
    }
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some(text) if FIND_VALUED.contains(&text) => {
                if iter
                    .next()
                    .is_some_and(|value| dashed(value) || !inert(value))
                {
                    return OptionKind::Unknown;
                }
            }
            Some(_) => {}
            None => return OptionKind::Unknown,
        }
    }
    OptionKind::Reads
}

/// The subcommands of git that change the repository or the work tree.
pub(super) const GIT_WRITERS: [&str; 22] = [
    "add",
    "commit",
    "push",
    "pull",
    "fetch",
    "merge",
    "rebase",
    "reset",
    "checkout",
    "switch",
    "restore",
    "clean",
    "stash",
    "rm",
    "mv",
    "init",
    "clone",
    "cherry-pick",
    "revert",
    "apply",
    "am",
    "gc",
];

/// Returns the subcommand of a `git` command.
///
/// It comes after the options that only choose where to look and how to page.
pub(crate) fn git_subcommand(args: &[Arg]) -> Option<&str> {
    let mut at = 0;
    loop {
        match args.get(at)?.known()? {
            "-C" => at += 2,
            "--no-pager" | "-P" | "--no-optional-locks" => at += 1,
            other if other.starts_with('-') => return None,
            other => return Some(other),
        }
    }
}

/// Returns the effect of `git`'s subcommand.
///
/// The subcommand comes after the options that only choose where to look and
/// how to page.
///
/// The option `-c`, and every other option before the subcommand, can make
/// git run a command. So they are not read.
pub(super) fn git(args: &[Arg]) -> OptionKind {
    let mut at = 0;
    let subcommand = loop {
        let Some(text) = args.get(at).and_then(Arg::known) else {
            return OptionKind::Unknown;
        };
        match text {
            "-C" => at += 2,
            "--no-pager" | "-P" | "--no-optional-locks" => at += 1,
            other if other.starts_with('-') => return OptionKind::Unknown,
            other => break other,
        }
    };
    let rest = args.get(at + 1..).unwrap_or_default();
    match subcommand {
        // Each knows the options that read; any other is `Unknown`, and
        // `--output` writes a file (see [`git`]).
        "status" | "log" | "diff" | "show" | "blame" | "rev-parse" | "ls-files" => {
            super::git::read_only_args(subcommand, rest)
                .map_or(OptionKind::Unknown, |reading| reading.effect)
        }
        "branch" => listing(rest, &BRANCH),
        "tag" => listing(rest, &TAG),
        "remote" => match rest {
            [] => OptionKind::Reads,
            [only] if matches!(only.known(), Some("-v" | "--verbose")) => OptionKind::Reads,
            [first, ..]
                if matches!(
                    first.known(),
                    Some(
                        "add"
                            | "remove"
                            | "rm"
                            | "rename"
                            | "set-url"
                            | "set-head"
                            | "set-branches"
                            | "prune"
                            | "update"
                    )
                ) =>
            {
                OptionKind::Changes
            }
            _ => OptionKind::Unknown,
        },
        other if GIT_WRITERS.contains(&other) => OptionKind::Changes,
        _ => OptionKind::Unknown,
    }
}

/// The flags of a git subcommand that lists and can also write.
///
/// They are split into what only lists, what takes a value, and what writes. An
/// operand names the thing to create, unless the subcommand is listing
/// (`--list` takes patterns).
pub(super) struct GitListing {
    pub(super) flags: &'static [&'static str],
    pub(super) valued: &'static [&'static str],
    pub(super) writes: &'static [&'static str],
    /// Letters allowed in a bundle of short flags (`-avv`), digits too.
    pub(super) letters: &'static str,
    /// Letters that write.
    pub(super) writing: &'static str,
}

pub(super) const BRANCH: GitListing = GitListing {
    flags: &[
        "--all",
        "--remotes",
        "--verbose",
        "--show-current",
        "--list",
        "--color",
        "--no-color",
        "--column",
        "--no-column",
        "--ignore-case",
        "--abbrev",
        "--no-abbrev",
        "--omit-empty",
    ],
    valued: &[
        "--contains",
        "--no-contains",
        "--merged",
        "--no-merged",
        "--points-at",
        "--sort",
        "--format",
    ],
    writes: &[
        "--delete",
        "--move",
        "--copy",
        "--force",
        "--set-upstream-to",
        "--unset-upstream",
        "--track",
        "--no-track",
        "--edit-description",
        "--create-reflog",
    ],
    letters: "arvi",
    writing: "dDmMcCfut",
};

pub(super) const TAG: GitListing = GitListing {
    flags: &[
        "--list",
        "--color",
        "--no-color",
        "--column",
        "--no-column",
        "--ignore-case",
    ],
    valued: &[
        "--contains",
        "--no-contains",
        "--merged",
        "--no-merged",
        "--points-at",
        "--sort",
        "--format",
    ],
    writes: &[
        "--delete",
        "--annotate",
        "--sign",
        "--local-user",
        "--force",
        "--message",
        "--file",
        "--cleanup",
        "--create-reflog",
    ],
    letters: "lni",
    writing: "dasufmF",
};

/// Returns the effect of `git branch` and `git tag`.
///
/// They only read when they only list.
///
/// They list when every flag is one that lists and there is no operand to
/// create (`git branch topic` makes one). Patterns after `--list` are not
/// operands to create.
pub(super) fn listing(args: &[Arg], spec: &GitListing) -> OptionKind {
    let (mut changes, mut unknown, mut operand, mut list) = (false, false, false, false);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            unknown = true;
            continue;
        };
        if text == "--" {
            operand |= iter.next().is_some();
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, false), |(name, _)| (name, true));
            let name = format!("--{name}");
            if spec.writes.contains(&name.as_str()) {
                changes = true;
            } else if spec.valued.contains(&name.as_str()) {
                if !value {
                    unknown |= iter.next().is_some_and(dashed);
                }
            } else if spec.flags.contains(&name.as_str()) {
                list |= name == "--list";
            } else {
                unknown = true;
            }
        } else if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            for letter in bundle.chars() {
                // `-l` lists, with patterns, where it is a letter at all.
                list |= letter == 'l' && spec.letters.contains('l');
                if spec.writing.contains(letter) {
                    changes = true;
                } else if !spec.letters.contains(letter) && !letter.is_ascii_digit() {
                    unknown = true;
                }
            }
        } else {
            operand = true;
        }
    }
    if changes || (operand && !list && !unknown) {
        OptionKind::Changes
    } else if unknown {
        OptionKind::Unknown
    } else {
        OptionKind::Reads
    }
}

/// Returns the table for PowerShell, by the cmdlet's name.
///
/// An alias the guard knows is already its cmdlet.
pub(super) fn powershell(key: &str, unit: &Unit) -> OptionKind {
    match key {
        "get-childitem" | "get-content" | "select-string" | "get-item" | "get-location"
        | "test-path" | "resolve-path" | "write-output" | "write-host" | "where-object"
        | "select-object" | "sort-object" | "measure-object" | "cat" | "gc" | "type" | "sls"
        | "echo" | "pwd" => OptionKind::Reads,
        "remove-item"
        | "copy-item"
        | "move-item"
        | "set-content"
        | "add-content"
        | "out-file"
        | "tee-object"
        | "new-item"
        | "rename-item"
        | "clear-content"
        | "set-itemproperty"
        | "new-itemproperty"
        | "remove-itemproperty"
        | "set-acl"
        | "stop-process"
        | "mkdir"
        | "md"
        | "ren" => OptionKind::Changes,
        "git" => git(&unit.args),
        key if TOOLS.contains(&key) => OptionKind::Changes,
        _ => OptionKind::Unknown,
    }
}

/// Returns the table for cmd.
pub(super) fn cmd(key: &str, unit: &Unit) -> OptionKind {
    match key {
        "dir" | "type" | "findstr" | "echo" | "cd" | "chdir" => OptionKind::Reads,
        "del" | "erase" | "rd" | "rmdir" | "md" | "mkdir" | "copy" | "xcopy" | "move" | "ren"
        | "rename" | "robocopy" | "attrib" | "icacls" | "takeown" | "format" | "diskpart"
        | "reg" | "taskkill" | "tskill" | "shutdown" => OptionKind::Changes,
        "git" => git(&unit.args),
        key if TOOLS.contains(&key) => OptionKind::Changes,
        _ => OptionKind::Unknown,
    }
}
