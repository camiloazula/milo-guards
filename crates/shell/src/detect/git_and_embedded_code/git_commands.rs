//! git's commands that throw work away.
//!
//! They are a forced push, a clean, a reset and a checkout.

use super::git_config::{
    config_executes, config_set, environment_config, harmless_setting, Environment, TemplateCopy,
};
use crate::detect::hedged;
use crate::detect::Checker;
use crate::finding_message::Message;
use crate::launch::{git_global, git_long, is_submodule, Global};
use crate::unit::{could_be, has_flag, may_be_option, operands, unknown_start, Arg, Unit};
use crate::{Rule, Shell};

/// How [`Subcommand::judge`] reads a dynamic argument.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnknownWords {
    /// As no option: only the options the line shows count.
    Operands,
    /// As any option that throws work away, for a hedged answer.
    MayBeOptions,
}

impl Checker<'_> {
    /// Judges the git commands that throw work away.
    ///
    /// A dynamic argument may be the option that makes one do so (`git push $F
    /// origin main`, `git push "-$F" origin main`, see [`may_be_option`]). It
    /// is taken as given, and the finding says it may (see [`hedged`]). An
    /// option that keeps work is taken only as written.
    pub(super) fn judge_git(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let global = git_global(args);
        // The config the line gives git through its environment, as `-c`
        // gives it (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_KEY_0`).
        let environment = environment_config(unit);
        let given = global.configs.len();
        let configs: Vec<&str> = global
            .configs
            .iter()
            .copied()
            .chain(environment.configs.iter().map(String::as_str))
            .collect();
        self.judge_git_global_config(unit, &global, &environment, &configs);
        let Some(sub) = self.git_subcommand(args, global.at) else {
            return;
        };
        let repository = global.repository;
        let rest = &args[global.at + 1..];
        // `git clone -c KEY=VALUE` (`--config`) sets config in the new
        // repository, which the clone itself already uses (its
        // `core.sshCommand`), as `git -c` does.
        if sub == "clone" {
            self.judge_clone_config(unit, rest);
        }
        // Both copy a template folder, hooks included, into the repository
        // they make.
        if matches!(sub, "clone" | "init") {
            let (given, environment) = configs.split_at(given);
            let clone_or_init = TemplateCopy {
                sub,
                repository,
                rest,
                given,
                environment,
            };
            self.judge_template_hooks(unit, clone_or_init);
        }
        let command = Subcommand {
            name: sub,
            rest,
            shell: unit.shell,
            operands: operands(rest, &[]),
            force_needless: lets_clean_without_force(&configs),
            // Whether git's own options move it to another repository, where
            // a dry run typed in this folder would list something else.
            elsewhere: args[..global.at].iter().filter_map(Arg::known).any(|text| {
                text == "-C" || text.starts_with("--git-dir") || text.starts_with("--work-tree")
            }),
        };
        if let Some((rule, message)) = command.judge(UnknownWords::Operands) {
            self.add_finding(rule, message, repository);
        } else if let Some((rule, message)) = command.judge(UnknownWords::MayBeOptions) {
            let message = Message {
                reason: hedged(&message.reason),
                ..message
            };
            self.add_finding(rule, message, repository);
        }
    }

    /// Judges what git's own options and config say before its subcommand:
    ///
    /// - a setting that makes it run a command, and the command where shown
    /// - the files, repository and programs folder it is pointed at
    /// - a dynamic setting
    fn judge_git_global_config(
        &mut self,
        unit: &Unit,
        global: &Global<'_>,
        environment: &Environment,
        configs: &[&str],
    ) {
        // A `-c` config value that makes git run a command of its own: an
        // alias body starting `!`, or a program git calls (pager, editor,
        // ssh, hooks).
        if configs.iter().any(|config| config_executes(config)) {
            self.add_finding(
                Rule::Unknown,
                "runs a command through git config",
                global.repository,
            );
        }
        for config in configs {
            self.judge_config_command(unit, config);
        }
        self.judge_git_config_files(unit);
        self.judge_git_config_includes(unit, configs);
        self.judge_git_repository(unit, &global.folders, &global.places);
        self.judge_git_exec_path(unit, &global.exec_paths);
        // A setting whose value is dynamic may be any of those, unless what is
        // written of it names a key whose value git never runs.
        let unread_setting = global
            .unread
            .iter()
            .find(|setting| !harmless_setting(setting, unit.shell))
            .map(|setting| setting.arg)
            .or(environment.unread.as_ref());
        if let Some(setting) = unread_setting {
            self.add_finding(
                Rule::Unknown,
                "gives git config only known when it runs",
                Some(setting),
            );
        }
    }

    /// Returns the git subcommand at `at` in `args`, when it is written.
    ///
    /// A dynamic subcommand may be any of them, those that throw work away
    /// among them (`git $CMD`: `clean -fdx`, `reset --hard`, `push --force`).
    /// PowerShell's `"$null"` is an empty string, which git refuses as a
    /// subcommand.
    fn git_subcommand<'a>(&mut self, args: &'a [Arg], at: usize) -> Option<&'a str> {
        let sub = args.get(at).filter(|arg| !matches!(arg, Arg::Null))?;
        let known = sub.known();
        if known.is_none() {
            self.add_finding(
                Rule::Unknown,
                "runs a git command only known when it runs",
                args.get(at),
            );
        }
        known
    }
}

/// Returns whether a `-c` setting lets `git clean` delete without `-f`: `clean.requireForce=false`.
fn lets_clean_without_force(configs: &[&str]) -> bool {
    configs.iter().any(|config| {
        config.split_once('=').is_some_and(|(key, value)| {
            key.eq_ignore_ascii_case("clean.requireforce")
                && matches!(
                    value.to_ascii_lowercase().as_str(),
                    "false" | "0" | "no" | "off"
                )
        })
    })
}

/// A git subcommand and the options it is given, read for what throws work
/// away.
struct Subcommand<'a> {
    name: &'a str,
    /// The arguments after the subcommand.
    rest: &'a [Arg],
    shell: Shell,
    /// The arguments of `rest` that are not options.
    operands: Vec<&'a Arg>,
    /// A `-c` setting lets `clean` delete without `-f`.
    force_needless: bool,
    /// git's own options move it to another repository.
    elsewhere: bool,
}

/// What stands beside an option that deletes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beside {
    /// A listing (`-l`, and `-v` for a tag).
    Listing,
    /// Nothing that lists.
    Nothing,
}

impl Beside {
    /// Returns `Listing` when `lists`, else `Other`.
    fn of(lists: bool) -> Self {
        if lists {
            Self::Listing
        } else {
            Self::Nothing
        }
    }
}

impl Subcommand<'_> {
    /// Returns whether the option is written, in its short or long form.
    ///
    /// A long one counts as git takes it (see [`git_flag`]).
    fn flag(&self, short: Option<char>, long: Option<&str>) -> bool {
        git_flag(self.rest, short, long)
    }

    /// Returns whether a dynamic argument may be the option.
    fn unread(&self, short: Option<char>, long: Option<&str>) -> bool {
        may_be_option(self.rest, self.shell, |start| could_be(start, short, long))
    }

    /// Returns whether the option is written, or a dynamic argument may be it.
    ///
    /// The dynamic argument counts only with `maybe`.
    fn may(&self, maybe: bool, short: Option<char>, long: Option<&str>) -> bool {
        self.flag(short, long) || (maybe && self.unread(short, long))
    }

    /// Works as [`Self::may`] does, but a dynamic argument is no delete beside a listing.
    ///
    /// Both `git branch` and `git tag` refuse a delete beside `-l`, and a tag
    /// beside `-v` too.
    fn deletes(
        &self,
        maybe: bool,
        short: Option<char>,
        long: Option<&str>,
        beside: Beside,
    ) -> bool {
        self.flag(short, long) || (maybe && beside == Beside::Nothing && self.unread(short, long))
    }

    /// Returns the first operand, when it is written.
    fn first(&self) -> Option<&str> {
        self.operands.first().and_then(|arg| arg.known())
    }

    /// Judges what the line does with the options it shows.
    ///
    /// With [`UnknownWords::MayBeOptions`], a dynamic argument is also taken as
    /// an option that throws work away.
    fn judge(&self, unknown: UnknownWords) -> Option<(Rule, Message)> {
        let maybe = unknown == UnknownWords::MayBeOptions;
        match self.name {
            "push" => self.push_said(maybe),
            "filter-branch" | "filter-repo" => {
                Some((Rule::GitHistory, "rewrites the repository's history".into()))
            }
            "reflog" if matches!(self.first(), Some("expire" | "delete")) => Some((
                Rule::GitHistory,
                "removes what git keeps to undo mistakes".into(),
            )),
            "gc" => self.gc_said(maybe),
            "config" => {
                let (rule, reason) = config_set(self.rest, self.shell)?;
                Some((rule, reason.into()))
            }
            _ => self.discards(maybe),
        }
    }

    /// Returns the finding of a command that discards changes, a branch, a tag or stash.
    #[allow(
        clippy::too_many_lines,
        reason = "a table of git commands, one arm each"
    )]
    fn discards(&self, maybe: bool) -> Option<(Rule, Message)> {
        let first = self.first();
        let lists = self.flag(Some('l'), Some("list"));
        let may = |short, long| self.may(maybe, short, long);
        Some(match self.name {
            "reset" if may(None, Some("hard")) => (
                Rule::GitDiscard,
                Message::instead("throws away uncommitted changes", STASH_FIRST),
            ),
            "clean"
                if (self.force_needless || may(Some('f'), Some("force")))
                    && !git_dry_run(self.rest) =>
            {
                (
                    Rule::GitDiscard,
                    Message::instead(
                        "deletes untracked files",
                        match clean_dry_run(self.rest) {
                            Some(dry) if !self.elsewhere => {
                                format!("list what would go first (`{dry}`)")
                            }
                            _ => CLEAN_SAME.to_string(),
                        },
                    ),
                )
            }
            "checkout" if may(Some('f'), Some("force")) || self.discards_paths() => {
                (Rule::GitDiscard, Message::instead(CHANGES, STASH_FIRST))
            }
            "restore"
                if !self.flag(Some('S'), Some("staged")) || may(Some('W'), Some("worktree")) =>
            {
                (Rule::GitDiscard, Message::instead(CHANGES, STASH_FIRST))
            }
            "switch" if may(None, Some("discard-changes")) || may(Some('f'), Some("force")) => {
                (Rule::GitDiscard, Message::instead(CHANGES, STASH_FIRST))
            }
            "stash" if matches!(first, Some("drop" | "clear")) => {
                (Rule::GitDiscard, "deletes stashed changes".into())
            }
            "branch"
                if self.deletes(maybe, Some('D'), None, Beside::of(lists))
                    || (self.flag(Some('d'), Some("delete"))
                        && self.flag(Some('f'), Some("force"))) =>
            {
                (
                    Rule::GitDiscard,
                    Message::instead(
                        "deletes a branch even if it is not merged",
                        "use `git branch -d`, which keeps a branch that is not merged",
                    ),
                )
            }
            "update-ref" if may(Some('d'), None) => (Rule::GitDiscard, "deletes a ref".into()),
            // A tag has no reflog to bring it back from.
            "tag"
                if self.deletes(
                    maybe,
                    Some('d'),
                    Some("delete"),
                    Beside::of(lists || self.flag(Some('v'), Some("verify"))),
                ) =>
            {
                (Rule::GitDiscard, "deletes a tag".into())
            }
            // A tag given again by force moves; where it pointed is gone.
            "tag"
                if self.flag(Some('f'), Some("force"))
                    && !self.operands.is_empty()
                    && !self.flag(Some('l'), Some("list"))
                    && !self.flag(Some('v'), Some("verify")) =>
            {
                (
                    Rule::GitDiscard,
                    "moves a tag, losing where it pointed".into(),
                )
            }
            sub if is_submodule(sub)
                && first == Some("update")
                && may(Some('f'), Some("force")) =>
            {
                (Rule::GitDiscard, "throws away changes in submodules".into())
            }
            sub if is_submodule(sub)
                && first == Some("deinit")
                && may(Some('f'), Some("force")) =>
            {
                (Rule::GitDiscard, "throws away a submodule's changes".into())
            }
            "worktree" if first == Some("remove") && may(Some('f'), Some("force")) => (
                Rule::GitDiscard,
                "deletes a worktree with its changes".into(),
            ),
            _ => return None,
        })
    }

    /// Returns whether a `git checkout` is given paths to overwrite.
    ///
    /// It is given them when it names any path after `--`, or the whole folder (`.`).
    fn discards_paths(&self) -> bool {
        self.rest
            .iter()
            .position(|arg| arg.known() == Some("--"))
            .is_some_and(|dashes| dashes + 1 < self.rest.len())
            || self.operands.iter().any(|arg| arg.known() == Some("."))
    }

    /// Returns the finding of a `git gc` that prunes at once.
    ///
    /// It prunes at once with `--prune=now` or `--prune=all`, also as a prefix of the option.
    /// An argument that may be one of them counts too.
    fn gc_said(&self, maybe: bool) -> Option<(Rule, Message)> {
        let prunes = (maybe && self.unread(None, Some("prune")))
            || self.rest.iter().filter_map(Arg::known).any(|text| {
                text.split_once('=').is_some_and(|(name, value)| {
                    matches!(value, "now" | "all") && git_long(name, "prune")
                })
            });
        prunes.then(|| {
            (
                Rule::GitHistory,
                "removes what git keeps to undo mistakes".into(),
            )
        })
    }

    /// Returns the finding of a push that rewrites or deletes.
    ///
    /// Such a push is a force (in any form), a mirror, a delete or a prune. It
    /// is also one with a refspec that forces or deletes.
    fn push_said(&self, maybe: bool) -> Option<(Rule, Message)> {
        let pushes = self.may(maybe, Some('f'), Some("force"))
            || self.flag(None, Some("force-with-lease"))
            || self.flag(None, Some("force-if-includes"))
            || self.flag(None, Some("mirror"))
            || self.flag(Some('d'), Some("delete"))
            || self.flag(None, Some("prune"))
            || self
                .operands
                .iter()
                .any(|arg| forced_refspec(arg, self.shell));
        pushes.then(|| (Rule::GitRemote, self.push(maybe)))
    }

    /// Returns what a push that rewrites or deletes says, with `maybe` as above.
    ///
    /// - A force says to lease instead.
    /// - A lease alone (`git push --force-with-lease`) rewrites a branch only
    ///   when nobody pushed to it since, and says so.
    /// - A lease beside anything that forces, deletes or is dynamic is taken as
    ///   a plain force, with no advice.
    ///
    /// The lease is already written there, and leasing a delete still deletes.
    fn push(&self, maybe: bool) -> Message {
        let forces = self.flag(Some('f'), Some("force"))
            || (maybe && self.unread(Some('f'), Some("force")))
            || self
                .operands
                .iter()
                .any(|arg| refspec_starts(arg, self.shell, '+'));
        // Written as the lease, not as `--force`, which git also takes
        // as a prefix of `--force-with-lease` but reads as itself.
        let lease = self
            .rest
            .iter()
            .filter_map(Arg::known)
            .take_while(|text| *text != "--")
            .any(|text| text.starts_with("--force-w"));
        let deletes = self.flag(None, Some("mirror"))
            || self.flag(Some('d'), Some("delete"))
            || self.flag(None, Some("prune"))
            || self
                .operands
                .iter()
                .any(|arg| refspec_starts(arg, self.shell, ':'));
        let leased = lease
            && !self.unread(Some('f'), Some("force"))
            && !deletes
            && self.operands.iter().all(|arg| arg.known().is_some());
        if forces {
            if lease || deletes {
                REWRITES.into()
            } else {
                Message::instead(REWRITES, "use `git push --force-with-lease`")
            }
        } else if leased {
            "rewrites a branch on the remote unless someone pushed since".into()
        } else {
            REWRITES.into()
        }
    }
}

/// What a push that rewrites or deletes says, when nothing better is known.
const REWRITES: &str = "rewrites or deletes branches on the remote";

/// Advice for a deleting `git clean` whose dry run cannot be spelled out.
///
/// The dry run cannot be spelled out from the line in two cases. One is when it
/// moves git to another repository. The other is when an argument that may be
/// an option is dynamic.
const CLEAN_SAME: &str = "list what would go first with `git clean -n` and the same options";

/// What to do instead of throwing changes away.
const STASH_FIRST: &str = "stash the changes first (`git stash`)";

/// What a checkout, restore or switch that throws changes away says.
const CHANGES: &str = "throws away changes to files";

/// Returns whether a `git push` operand is a refspec that forces or deletes a branch.
///
/// It forces with `+main` and deletes with `:main` on the remote (see
/// [`refspec_starts`]).
fn forced_refspec(arg: &Arg, shell: Shell) -> bool {
    refspec_starts(arg, shell, '+') || refspec_starts(arg, shell, ':')
}

/// Returns whether a `git push` operand starts with `start`.
///
/// It counts when written so, or when dynamic and starting so (`"+$B"`),
/// whatever the rest holds.
fn refspec_starts(arg: &Arg, shell: Shell, start: char) -> bool {
    match arg.known() {
        Some(text) => text.starts_with(start),
        None => unknown_start(arg, shell).is_some_and(|text| text.starts_with(start)),
    }
}

/// Returns the dry run of a `git clean` that deletes.
///
/// It is `git clean -n`, with the `-d`, `-x` and `-X` it is given. So it lists
/// what the same clean would delete in its folders and among the ignored files.
/// Its options are read as [`git_dry_run`] reads them: the value of
/// `-e`/`--exclude` is a pattern. `None` when an argument before `--` is
/// dynamic. It may hold a `-d` or `-x` the dry run would then leave out.
fn clean_dry_run(args: &[Arg]) -> Option<String> {
    let mut options = String::from("n");
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let text = arg.known()?;
        if text == "--" {
            break;
        }
        if text.starts_with("--") {
            if !text.contains('=') && git_long(text, "exclude") {
                words.next();
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            if !bundle.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let (flags, pattern) = bundle.split_once('e').unwrap_or((bundle, ""));
            for short in flags.chars().filter(|c| matches!(c, 'd' | 'x' | 'X')) {
                if !options.contains(short) {
                    options.push(short);
                }
            }
            if bundle.contains('e') && pattern.is_empty() {
                words.next();
            }
        }
    }
    Some(format!("git clean -{options}"))
}

/// Returns whether `git clean` is left a dry run by its options.
///
/// git reads them in order, so the last of `-n`, `--dry-run` and
/// `--no-dry-run` wins. Each may also be given as a prefix (`--dry`,
/// `--no-d`). A prefix of `--no-` names several options, so git refuses it,
/// and it is taken as a dry run off. The value of `-e`/`--exclude` is not an
/// option: in `-enx` and in `-e -n` the `n` is a pattern.
fn git_dry_run(args: &[Arg]) -> bool {
    let mut dry = false;
    let mut words = args.iter().filter_map(Arg::known);
    while let Some(text) = words.next() {
        if text == "--" {
            break;
        }
        if text.starts_with("--") {
            if git_long(text, "dry-run") {
                dry = true;
            } else if git_long(text, "no-dry-run") {
                dry = false;
            } else if !text.contains('=') && git_long(text, "exclude") {
                words.next();
            }
        } else if let Some(bundle) = text.strip_prefix('-') {
            if !bundle.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let (options, pattern) = bundle.split_once('e').unwrap_or((bundle, ""));
            if options.contains('n') {
                dry = true;
            }
            if bundle.contains('e') && pattern.is_empty() {
                words.next();
            }
        }
    }
    dry
}

/// Returns a git option, as [`has_flag`] finds one, or a prefix of a long one.
///
/// git takes a prefix of a long option as the option (`--h` is `--hard`, see
/// [`git_long`]).
pub(super) fn git_flag(args: &[Arg], short: Option<char>, long: Option<&str>) -> bool {
    has_flag(args, short, long)
        || long.is_some_and(|long| {
            args.iter()
                .filter_map(Arg::known)
                .take_while(|text| *text != "--")
                .any(|text| git_long(text, long))
        })
}
