//! The git commands that write work tree files from data the line hides.
//!
//! The data is the files a patch, a commit or a branch move holds.

use super::git_commands::git_flag;
use crate::detect::Checker;
use crate::launch::{git_global, Global};
use crate::path::{pattern_folder, within};
use crate::unit::{operands, Arg, Unit};
use milo_guards_core::spelling::glob;

impl Checker<'_> {
    /// Judges git commands that write work tree files from data the line hides.
    ///
    /// - `apply` writes the files a patch names, below the folder git runs in.
    /// - `am`, `cherry-pick`, `revert`, `stash apply` and `pop`, `read-tree
    ///   -u` and `checkout-index` write the files a patch, a commit or the
    ///   index holds, anywhere in the work tree. So does a branch move (see
    ///   [`moves_branch`]).
    /// - `checkout` and `restore` given paths write the files a revision
    ///   holds below them.
    ///
    /// Each may change a protected path the folder holds (see
    /// [`Checker::judge_changes_in`]). The folder git runs in is `-C`'s, or the one
    /// the line is in. The top of the work tree is the workspace folder that
    /// holds it. It is dynamic outside every workspace folder.
    pub(super) fn judge_git_work_tree(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let Global { at, repository, .. } = git_global(args);
        let Some(sub) = args.get(at).and_then(Arg::known) else {
            return;
        };
        let rest = &args[at + 1..];
        let flag = |short: Option<char>, long: Option<&str>| git_flag(rest, short, long);
        let scope = unit.scope();
        let (folder, top) = self.work_tree_folders(unit, &args[..at], repository);
        let anywhere = patches_anywhere(sub, rest);
        // A branch move writes what the commit it moves to holds, anywhere
        // in the work tree; it is not a write to the folder git runs in.
        let before = self.found.len();
        if moves_branch(sub, rest) {
            self.judge_changes_in(shell, scope, &top);
        }
        // What the move may change holds what its paths may.
        let moved_found = self.found.len() > before;
        if anywhere {
            let before = self.found.len();
            self.judge_folder_write(shell, scope, &folder, "patches files in");
            if self.found.len() == before {
                self.judge_changes_in(shell, scope, &top);
            }
            return;
        }
        match sub {
            // `--check`, `--stat`, `--numstat` and `--summary` only report,
            // unless `--apply` turns the patching back on.
            "apply"
                if !flag(None, Some("cached"))
                    && (flag(None, Some("apply"))
                        || !(flag(None, Some("check"))
                            || flag(None, Some("stat"))
                            || flag(None, Some("numstat"))
                            || flag(None, Some("summary")))) =>
            {
                self.judge_folder_write(shell, scope, &folder, "patches files in");
            }
            "checkout" | "restore" => {
                if sub == "restore"
                    && flag(Some('S'), Some("staged"))
                    && !flag(Some('W'), Some("worktree"))
                {
                    return;
                }
                // Paths read from a file or the input may be any in the
                // work tree, `:/` among them.
                if flag(None, Some("pathspec-from-file")) {
                    self.judge_changes_in(shell, scope, &top);
                    return;
                }
                if moved_found {
                    return;
                }
                for spec in pathspecs(sub, rest) {
                    let start = match spec.start {
                        PathspecStart::Top => &top,
                        PathspecStart::Folder => &folder,
                    };
                    let path = within(Some(start), &spec.reach, shell);
                    self.judge_changes_in(shell, scope, &path);
                }
            }
            _ => {}
        }
    }
}

impl Checker<'_> {
    /// Returns the folder git runs in and the top of its work tree.
    ///
    /// They are given git's own options `global` and the folder `-C` names, if
    /// any.
    ///
    /// `--work-tree` moves the work tree where the line may not show: both are
    /// dynamic.
    fn work_tree_folders(
        &self,
        unit: &Unit,
        global: &[Arg],
        repository: Option<&Arg>,
    ) -> (Arg, Arg) {
        let unknown = || Arg::Unknown("the work tree git is given".to_string());
        if global
            .iter()
            .any(|arg| arg.text().starts_with("--work-tree"))
        {
            return (unknown(), unknown());
        }
        let folder = repository
            .cloned()
            .unwrap_or_else(|| Arg::Known(".".to_string()));
        let top = self
            .resolver
            .workspace_of(unit.scope().dir, &folder, unit.shell)
            .unwrap_or_else(unknown);
        (folder, top)
    }
}

/// Returns whether the git subcommand `sub`, given `rest`, writes files anywhere.
///
/// Such subcommands write anywhere in the work tree. They are `am`,
/// `cherry-pick`, `revert`, `stash apply` and `pop`, `read-tree -u` and
/// `checkout-index`.
fn patches_anywhere(sub: &str, rest: &[Arg]) -> bool {
    let flag = |short: Option<char>, long: Option<&str>| git_flag(rest, short, long);
    match sub {
        "am" => !flag(None, Some("quit")) && !flag(None, Some("show-current-patch")),
        "cherry-pick" | "revert" => !flag(None, Some("quit")),
        "stash" => matches!(rest.first().and_then(Arg::known), Some("apply" | "pop")),
        "read-tree" => flag(Some('u'), None),
        "checkout-index" => !flag(None, Some("temp")),
        _ => false,
    }
}

/// Returns whether a git subcommand moves the work tree to another commit or branch.
///
/// That rewrites what it holds from history the line does not show. These
/// move it:
/// - `pull`, but not a dry run;
/// - `merge` and `rebase`, but not with the options that only end or show
///   one in progress (`--abort` moves back);
/// - `switch` given a branch or a start point, or `--orphan`, which empties
///   the work tree;
/// - `checkout` given one operand that may name a revision and no paths
///   after `--`;
/// - `reset --merge`, and `reset --keep` given a commit;
/// - `bisect`, but not the subcommands that only show (`log`, `view`,
///   `visualize`, `terms`, `help`), nor a `start` that checks nothing out
///   (`--no-checkout`, or no revision).
///
/// A dynamic word may be one or none, or several. So a `checkout` with one is
/// taken as a move. Only an option as written stops a move. `-h` and `--help`
/// stop every one, since git then only shows how to use it.
fn moves_branch(sub: &str, rest: &[Arg]) -> bool {
    let flag = |long: &str| git_flag(rest, None, Some(long));
    let help = rest
        .iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .any(|text| text == "-h" || text == "--help");
    if help {
        return false;
    }
    match sub {
        "pull" => !flag("dry-run"),
        "merge" => !(flag("quit") || flag("continue")),
        "rebase" => !(flag("quit") || flag("edit-todo") || flag("show-current-patch")),
        "reset" => flag("merge") || (flag("keep") && !operands(rest, &[]).is_empty()),
        "bisect" => bisect_moves(rest),
        "switch" => {
            flag("orphan")
                || !operands(
                    rest,
                    &[
                        "-c",
                        "-C",
                        "--create",
                        "--force-create",
                        "--orphan",
                        "--conflict",
                    ],
                )
                .is_empty()
        }
        "checkout" => checkout_moves(rest),
        _ => false,
    }
}

/// Returns whether `git bisect`, given `rest`, checks out a revision.
///
/// The subcommands that only show do not, nor does a `start` that checks
/// nothing out.
fn bisect_moves(rest: &[Arg]) -> bool {
    const TERMS: [&str; 4] = ["--term-old", "--term-new", "--term-bad", "--term-good"];
    let flag = |long: &str| git_flag(rest, None, Some(long));
    let dashes = rest
        .iter()
        .position(|arg| arg.known() == Some("--"))
        .unwrap_or(rest.len());
    let words = operands(&rest[..dashes], &TERMS);
    match words.split_first() {
        None => false,
        Some((first, revisions)) => match first.known() {
            Some("log" | "view" | "visualize" | "terms" | "help") => false,
            Some("start") => !flag("no-checkout") && !revisions.is_empty(),
            _ => true,
        },
    }
}

/// Returns whether `git checkout`, given `rest`, moves to a revision.
///
/// It does with one operand that may name one, and no paths after `--`.
fn checkout_moves(rest: &[Arg]) -> bool {
    let flag = |long: &str| git_flag(rest, None, Some(long));
    let dashes = rest.iter().position(|arg| arg.known() == Some("--"));
    let (before, after) = match dashes {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => (rest, &[][..]),
    };
    if !after.is_empty() || flag("pathspec-from-file") {
        return false;
    }
    let named = operands(
        before,
        &["-b", "-B", "--orphan", "--conflict", "--pathspec-from-file"],
    );
    named.iter().any(|arg| arg.known().is_none())
        || matches!(named.as_slice(), [only] if only.known().is_some_and(may_be_revision))
}

/// Returns whether `git checkout` may read an operand as a revision.
///
/// A name git refuses as a ref, and that no revision expression is either, is a
/// path (`.`, `..`, `./src`, `src/`, a wildcard, a Windows path). A commit
/// found by its message (`HEAD^{/fix*}`, `:/fix`) or a reflog entry
/// (`main@{1}`) may hold any of those, and is a revision.
fn may_be_revision(text: &str) -> bool {
    if text.contains("^{") || text.contains("@{") || text.starts_with(":/") {
        return true;
    }
    !(text.ends_with('/')
        || text.contains(['*', '?', '[', '\\'])
        || text.split('/').any(|part| part.starts_with('.')))
}

/// A path `git checkout` or `git restore` is given, as the folder it reaches below.
struct Pathspec {
    /// The folder the path reaches below, from where it starts.
    reach: Arg,
    /// Where the path starts.
    start: PathspecStart,
}

/// Where a pathspec starts.
#[derive(Clone, Copy)]
enum PathspecStart {
    /// At the top of the work tree (`:/`, `:(top)`).
    Top,
    /// In the folder git runs in.
    Folder,
}

/// Returns the paths `git checkout` or `git restore` is given.
///
/// The paths are what follows `--`, or every operand.
/// A revision among them is a name that holds nothing. A pathspec with a
/// wildcard matches at any depth below the folder it starts in, since git's
/// `*` matches `/` too. Magic is taken as the whole folder, the top of the
/// work tree for `:/` and `:(top)`.
fn pathspecs(sub: &str, rest: &[Arg]) -> Vec<Pathspec> {
    let value_options: &[&str] = if sub == "checkout" {
        &["-b", "-B", "--orphan", "--conflict", "--pathspec-from-file"]
    } else {
        &["-s", "--source", "--conflict", "--pathspec-from-file"]
    };
    let dashes = rest.iter().position(|arg| arg.known() == Some("--"));
    let paths: Vec<&Arg> = match dashes {
        Some(at) => rest[at + 1..].iter().collect(),
        None => operands(rest, value_options),
    };
    let whole = || Arg::Known(".".to_string());
    paths
        .into_iter()
        .map(|path| match path.known() {
            Some(text) if text.starts_with(":/") || top_magic(text) => Pathspec {
                reach: whole(),
                start: PathspecStart::Top,
            },
            Some(text) if text.starts_with(':') => Pathspec {
                reach: whole(),
                start: PathspecStart::Folder,
            },
            Some(text) if glob::has_wildcard(text) => Pathspec {
                reach: Arg::Known(pattern_folder(text)),
                start: PathspecStart::Folder,
            },
            _ => Pathspec {
                reach: path.clone(),
                start: PathspecStart::Folder,
            },
        })
        .collect()
}

/// Returns whether a pathspec's long magic names `top` (`:(top)x`, `:(glob,top)x`).
fn top_magic(text: &str) -> bool {
    text.strip_prefix(":(")
        .and_then(|magic| magic.split_once(')'))
        .is_some_and(|(magic, _)| {
            magic
                .split(',')
                .any(|word| word.trim().eq_ignore_ascii_case("top"))
        })
}
