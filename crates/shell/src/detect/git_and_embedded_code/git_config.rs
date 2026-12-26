//! The config git is given, and which of its settings run a command.
//!
//! git is given config by `-c`, a file, the variables it reads and
//! `git config`.

use crate::arg::OPAQUE;
use crate::detect::Checker;
use crate::launch::{git_global, git_long, Global, Unread};
use crate::unit::{
    self, may_split, operands, unknown_start, Arg, GivenValue, Unit, GIT_CONFIG_COUNT,
    GIT_CONFIG_PARAMETERS, GIT_TEMPLATE_DIR,
};
use crate::{Rule, Shell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A `git clone` or `git init`, read for the template folder it copies.
#[derive(Clone, Copy)]
pub(super) struct TemplateCopy<'a> {
    /// The subcommand: `clone` or `init`.
    pub(super) sub: &'a str,
    /// The folder `-C` moves git to.
    pub(super) repository: Option<&'a Arg>,
    /// The arguments after the subcommand.
    pub(super) rest: &'a [Arg],
    /// The config the line gives with `git -c`, in order.
    pub(super) given: &'a [&'a str],
    /// The config the line gives git through its environment.
    pub(super) environment: &'a [&'a str],
}

impl Checker<'_> {
    /// Judges the config `git clone -c` gives the new repository, as `git -c` is.
    ///
    /// `-c` is also `--config`, `--config=…`, and any start of its name (see
    /// [`git_long`]). One whose value git runs is `unknown`, "runs a command
    /// through git config". A dynamic one is too, unless its key is one git
    /// only records.
    pub(super) fn judge_clone_config(&mut self, unit: &Unit, rest: &[Arg]) {
        let shell = unit.shell;
        let mut run = Vec::new();
        let mut iter = rest.iter();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else {
                // `--config=$VALUE` and `-c$VALUE`: the value is dynamic, as
                // the next word's is.
                let joined = unit::unknown_joined(arg, |name| git_long(name, "config"))
                    .or_else(|| unit::unknown_attached(arg, |c| c == 'c', "obju"));
                if let Some(value) = joined {
                    self.judge_unread_config(&value, shell);
                }
                continue;
            };
            if text == "--" {
                break;
            }
            // `--config` is any start of it git takes (`--con`, `--conf`).
            let value = if text == "-c" || (git_long(text, "config") && !text.contains('=')) {
                iter.next().cloned()
            } else {
                text.split_once('=')
                    .filter(|(name, _)| git_long(name, "config"))
                    .map(|(_, value)| value)
                    .or_else(|| text.strip_prefix("-c").filter(|value| !value.is_empty()))
                    .map(|value| Arg::Known(value.to_string()))
            };
            let Some(value) = value else { continue };
            match value.known() {
                Some(config) if config_executes(config) => {
                    self.add_finding(Rule::Unknown, "runs a command through git config", None);
                    run.push(config.to_string());
                }
                Some(_) => {}
                None => self.judge_unread_config(&value, shell),
            }
        }
        let run: Vec<&str> = run.iter().map(String::as_str).collect();
        self.judge_config_commands(unit, &git_global(&unit.args), &run);
    }

    /// Judges the folder `git clone` or `git init` copies into the new repository.
    ///
    /// Its hooks come with it, and git runs them at the end of a clone and at
    /// a later commit. The folder is the first of these:
    /// - the `--template` the line gives;
    /// - the `GIT_TEMPLATE_DIR` it gives;
    /// - the `init.templateDir` of `git -c` (the last one) and of git's
    ///   environment config (each value it may hold, see
    ///   [`environment_config`]).
    ///
    /// clone's own `-c` is read after the copy, so it is no template. A
    /// variable holds any value the line may have given it (see
    /// [`template_variable`]). When none is sure, it may be unset, so the
    /// config is read too. A folder in a workspace is the workspace's own, as a
    /// script there is. One outside, or a dynamic one, is `unknown`. None,
    /// written as an empty value, copies nothing.
    pub(super) fn judge_template_hooks(&mut self, unit: &Unit, clone_or_init: TemplateCopy<'_>) {
        let TemplateCopy {
            sub,
            repository,
            rest,
            given,
            environment,
        } = clone_or_init;
        let mut found: Vec<(Arg, Option<&Arg>)> = Vec::new();
        if let Some(option) = template_option(rest) {
            found.push(option);
        } else {
            let variable = template_variable(unit);
            found.extend(
                variable
                    .values
                    .iter()
                    .map(|&value| (value.clone(), Some(value))),
            );
            if variable.past {
                found.push((Arg::Unknown(GIT_TEMPLATE_DIR.to_string()), None));
            }
            if variable.unset {
                let given = given
                    .iter()
                    .rev()
                    .find_map(|config| template_config(config));
                let environment = environment
                    .iter()
                    .filter_map(|config| template_config(config));
                found.extend(
                    given
                        .into_iter()
                        .chain(environment)
                        .map(|value| (Arg::Known(value.to_string()), None)),
                );
            }
        }
        // A relative folder is from where `git -C` moves it to.
        let moved = repository.map(|folder| {
            self.resolver
                .within(unit.dir.as_deref(), folder, unit.shell)
        });
        let outside = found.iter().find(|(value, _)| match value {
            Arg::Known(text) if text.is_empty() => false,
            Arg::Known(_) => self
                .resolver
                .workspace_of(moved.as_ref().or(unit.dir.as_deref()), value, unit.shell)
                .is_none(),
            _ => true,
        });
        if let Some(&(_, target)) = outside {
            let reason = if sub == "clone" {
                "runs a command through a template's hooks"
            } else {
                "installs a template's hooks"
            };
            self.add_finding(Rule::Unknown, reason, target);
        }
    }

    /// Judges the config file the line points git at, or the folder git looks in.
    ///
    /// Such config is config the guard does not read. It can run a command as
    /// `-c` can (`core.fsmonitor`, `core.pager`, an alias, `core.hooksPath`).
    ///
    /// A relative path is never the workspace's. Git moves to the repository
    /// `-C`, `--git-dir`, `GIT_DIR` or an operand names (`git-upload-pack
    /// /tmp/x`, `git fetch /tmp/x`). Or it moves to the top folder of the work
    /// tree. It reads the path from there.
    pub(super) fn judge_git_config_files(&mut self, unit: &Unit) {
        if let Some(file) = self.settings_from_variable("git", unit, unit.shell) {
            self.add_finding(Rule::Unknown, GIT_CONFIG_FILE, Some(&file));
        }
    }

    /// Judges the files `git -c include.path=…` reads config from.
    ///
    /// The same holds for `includeIf.<condition>.path`, in any case, and for
    /// both given through the environment.
    ///
    /// Git reads a file outside the workspace as it reads its own config, which
    /// can run a command (`core.fsmonitor`, `core.pager`, an alias). A relative
    /// path is no place the line shows, as for the config files the line points
    /// git at (see [`Self::judge_git_config_files`]).
    pub(super) fn judge_git_config_includes(&mut self, unit: &Unit, configs: &[&str]) {
        let outside = configs.iter().any(|config| {
            let Some((key, file)) = config.split_once('=') else {
                return false;
            };
            let key = key.trim().to_ascii_lowercase();
            let includes = key == "include.path"
                || key
                    .strip_prefix("includeif.")
                    .is_some_and(|rest| rest.len() > PATH_KEY.len() && rest.ends_with(PATH_KEY));
            includes
                && !self.is_git_value_ours(
                    unit,
                    unit.shell,
                    "GIT_CONFIG_GLOBAL",
                    &Arg::Known(file.to_string()),
                )
        });
        if outside {
            self.add_finding(Rule::Unknown, GIT_CONFIG_FILE, None);
        }
    }

    /// Judges the commands `configs` hand git, each as a line of its own, when shown.
    ///
    /// See [`config_command`] and [`Self::judge_shown_line`]. They run from a
    /// folder not known when git moves (`-C`, `--git-dir`, `--work-tree`). The
    /// settings are `unknown` still, which the callers of this say.
    pub(super) fn judge_config_commands(
        &mut self,
        unit: &Unit,
        global: &Global<'_>,
        configs: &[&str],
    ) {
        let (values, _) = unit
            .argument_variables
            .settings_values(unit::MOST_SETTINGS_VALUES);
        let moved = !global.folders.is_empty()
            || !global.places.is_empty()
            || values
                .iter()
                .any(|(name, _)| matches!(name.as_str(), "GIT_DIR" | "GIT_WORK_TREE"));
        let folder = if moved {
            Some(Rc::new(Arg::Unknown("the folder git moves to".to_string())))
        } else {
            unit.dir.clone()
        };
        // The alias git runs is the last one set by the subcommand's name.
        let (run, arguments) = unit
            .args
            .get(global.at..)
            .and_then(<[Arg]>::split_first)
            .and_then(|(sub, arguments)| {
                let alias = format!("alias.{}", sub.known()?);
                let run = configs.iter().rposition(|config| sets(config, &alias))?;
                Some((Some(run), arguments))
            })
            .unwrap_or_default();
        for (at, config) in configs.iter().enumerate() {
            let Some(command) = config_command(config) else {
                continue;
            };
            if run == Some(at) {
                let text = with_arguments(command, arguments);
                self.judge_shown_line(unit, folder.clone(), &text);
            } else {
                self.judge_shown_line(unit, folder.clone(), command);
            }
        }
    }

    /// Judges a dynamic config setting.
    ///
    /// It is `unknown`, unless what is written of it names a key whose value git
    /// never runs.
    fn judge_unread_config(&mut self, value: &Arg, shell: Shell) {
        let setting = Unread {
            arg: value,
            prefix: "",
        };
        if !harmless_setting(&setting, shell) {
            self.add_finding(
                Rule::Unknown,
                "gives git config only known when it runs",
                Some(value),
            );
        }
    }
}

/// Returns whether a git config `key=value` makes git run a command.
///
/// It does with an alias body starting `!`, or a key whose value git executes.
pub(super) fn config_executes(config: &str) -> bool {
    let Some((key, value)) = config.split_once('=') else {
        return false;
    };
    let key = key.trim().to_ascii_lowercase();
    if let Some(alias) = key.strip_prefix("alias.") {
        return !alias.is_empty() && value.trim_start().starts_with('!');
    }
    EXEC_CONFIG_KEYS.contains(&key.as_str())
}

/// Returns the shell command a setting `key=value` hands git, when the line shows it.
///
/// git passes these to a shell:
/// - an alias body after its `!` (`alias.x=!rm -rf ~`);
/// - the value of a key in [`SHELL_CONFIG_KEYS`] (`core.pager=rm -rf ~`);
/// - a `credential.helper` that starts with `!`, after it, or is an absolute path.
///
/// Another value is a program or a folder git names, not a command line.
pub(super) fn config_command(config: &str) -> Option<&str> {
    let (key, value) = config.split_once('=')?;
    let key = key.trim().to_ascii_lowercase();
    let command = if key.starts_with("alias.") {
        config_executes(config)
            .then(|| value.trim_start().strip_prefix('!'))
            .flatten()
    } else if key == "credential.helper" {
        value
            .strip_prefix('!')
            .or_else(|| value.starts_with('/').then_some(value))
    } else {
        SHELL_CONFIG_KEYS.contains(&key.as_str()).then_some(value)
    };
    command.filter(|command| !command.is_empty())
}

/// Returns whether the setting `key=value` sets `name`, in any letter case.
fn sets(config: &str, name: &str) -> bool {
    config
        .split_once('=')
        .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name))
}

/// Returns the shell alias `command` with the arguments git appends to it.
///
/// git appends them as `"$@"` does (`git -c alias.x='!rm -rf' x ~`). A plain
/// word stays as written, so `~` and a pattern are read as before. An argument
/// the line does not show stays dynamic.
fn with_arguments(command: &str, arguments: &[Arg]) -> String {
    let mut text = command.to_string();
    for arg in arguments {
        text.push(' ');
        match arg.known() {
            Some(word)
                if !word.is_empty()
                    && word.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || b"_./~*?-=:@%+,".contains(&byte)
                    }) =>
            {
                text.push_str(word);
            }
            Some(word) => {
                text.push('\'');
                text.push_str(&word.replace('\'', "'\\''"));
                text.push('\'');
            }
            None => {
                text.push('"');
                text.push_str(OPAQUE);
                text.push('"');
            }
        }
    }
    text
}

/// Returns whether `text` is an option of `git config` that sets no key.
///
/// Such an option reads or unsets.
fn is_config_reader(text: &str) -> bool {
    matches!(
        text,
        "--get"
            | "--get-all"
            | "--get-regexp"
            | "--get-urlmatch"
            | "--list"
            | "-l"
            | "--unset"
            | "--unset-all"
            | "--remove-section"
            | "--rename-section"
            | "--edit"
            | "-e"
    )
}

/// Returns what a `git config KEY VALUE` is when it sets a key git runs.
///
/// git runs that key's value.
///
/// `git config set KEY VALUE` (git 2.46) counts too. Such a key is an alias that
/// runs a command, or a program git calls. The other subcommands, the options that
/// read, and a key alone only read. A dynamic argument keeps its position. Such a key
/// may be any key. Such a value is judged by its key, as the known form is for a
/// key git runs the value of, and as `-c` is for any other (see [`harmless_key`]).
/// A dynamic option may be one that reads, and is taken as none.
pub(super) fn config_set(rest: &[Arg], shell: Shell) -> Option<(Rule, &'static str)> {
    if rest.iter().filter_map(Arg::known).any(is_config_reader) {
        return None;
    }
    let operands = operands(rest, &["--file", "-f", "--blob", "--type", "--default"]);
    let mut words = operands.into_iter();
    let first = words.next()?;
    let (key, value) = match first.known() {
        Some("set") => (words.next()?, words.next()),
        Some("get" | "unset" | "list" | "edit" | "rename-section" | "remove-section") => {
            return None;
        }
        _ => (first, words.next()),
    };
    const UNREAD: (Rule, &str) = (Rule::Unknown, "sets git config only known when it runs");
    const ALIAS: (Rule, &str) = (Rule::Unknown, "sets a git alias that runs a command");
    const PROGRAM: (Rule, &str) = (Rule::SystemSettings, "sets git config that runs a program");
    let Some(written) = key.known() else {
        // A key alone is read, unless it splits into a key and a value.
        return (value.is_some() || may_split(key, shell)).then_some(UNREAD);
    };
    let value = value?;
    let lower = written.trim().to_ascii_lowercase();
    let alias = lower
        .strip_prefix("alias.")
        .is_some_and(|name| !name.is_empty());
    if let Some(text) = value.known() {
        return config_executes(&format!("{written}={text}")).then_some(if alias {
            ALIAS
        } else {
            PROGRAM
        });
    }
    if alias {
        // A body sure to start with something other than `!` is a git
        // command.
        let start = (!may_split(value, shell))
            .then(|| unknown_start(value, shell))
            .flatten();
        let git_command = start.is_some_and(|start| {
            let start = start.trim_start();
            !start.is_empty() && !start.starts_with('!')
        });
        return (!git_command).then_some(ALIAS);
    }
    if EXEC_CONFIG_KEYS.contains(&lower.as_str()) {
        return Some(PROGRAM);
    }
    (may_split(value, shell) || !harmless_key(&lower)).then_some(UNREAD)
}

/// The config the line gives git through the variables git reads.
///
/// git reads them as its own `-c` (see
/// [`crate::unit::git_config_variable`]). Each variable is read as every
/// value the line may have given it where git runs.
pub(super) struct Environment {
    /// The `key=value` settings, as `-c` takes them.
    ///
    /// There is one for each value a variable may hold, the alternatives of a
    /// branch among them.
    pub(super) configs: Vec<String>,
    /// A value that may set any key and that the guard cannot read.
    ///
    /// It is dynamic, or one the guard does not read. It is one of these:
    /// - `GIT_CONFIG_PARAMETERS`;
    /// - a `GIT_CONFIG_COUNT` or `GIT_CONFIG_KEY_<n>`;
    /// - a `GIT_CONFIG_VALUE_<n>` of a key that is not sure to be harmless;
    /// - the variable itself, for a pair the line does not set;
    /// - the line's values past those read one by one ([`MOST_PAIRS`]).
    pub(super) unread: Option<Arg>,
}

/// The most `GIT_CONFIG_KEY_<n>` pairs read, and the most values of one variable.
///
/// A count above it, or more of either, may set any key.
const MOST_PAIRS: usize = 64;

/// The values the line may have given one of git's config variables.
///
/// They are the newest first, back to the newest the line surely gives.
#[derive(Default)]
pub(super) struct HeldConfig<'a> {
    pub(super) values: Vec<&'a Arg>,
    /// Whether one of them is sure, so no older value is read.
    sure: bool,
    /// Whether there are more than [`MOST_PAIRS`] to read.
    past: bool,
}

/// Reads what the line sets of the variables git takes config from.
///
/// This is for the git `unit` runs. The variables are:
/// - `GIT_CONFIG_PARAMETERS`, as git writes it for `-c`;
/// - the `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>` pairs below
///   `GIT_CONFIG_COUNT`, or every pair the line sets when it sets no count,
///   which may then be in the environment.
///
/// Each variable holds any value the line may have given it, as
/// `GIT_SSH_COMMAND` does. A value in a branch, a subshell, after `||` or a
/// command's own does not hide the one before it. So each holds every count
/// it may hold, and for each pair every key with every value, at most
/// [`MOST_PAIRS`] pairs. A pair whose key the line does not give may be any
/// key the environment holds.
pub(super) fn environment_config(unit: &Unit) -> Environment {
    let mut found = Environment {
        configs: Vec::new(),
        unread: None,
    };
    // One walk of the line's values, as every variable is read from it.
    let held = held_config_values(unit);
    let past = held.iter().find(|(_, held)| held.past);
    if let Some((name, _)) = past {
        note_unread(&mut found, &Arg::Unknown((*name).to_string()));
    }
    let values = |name: &str| held.get(name).map(|held| held.values.as_slice());
    for value in values(GIT_CONFIG_PARAMETERS).unwrap_or_default() {
        match value.known().and_then(parameters) {
            Some(configs) => found.configs.extend(configs),
            None => note_unread(&mut found, value),
        }
    }
    let indices = config_pair_indices(&held, &mut found);
    add_config_pairs(&held, indices, &mut found);
    found
}

/// Returns the values the line may have given each of git's config variables.
///
/// They are by the variable's name.
fn held_config_values(unit: &Unit) -> BTreeMap<&str, HeldConfig<'_>> {
    let mut held: BTreeMap<&str, HeldConfig<'_>> = BTreeMap::new();
    for GivenValue { name, value, sure } in unit.argument_variables.git_config_newest_sure_first() {
        let held = held.entry(name.as_str()).or_default();
        if held.sure || held.past {
            continue;
        }
        if held.values.len() == MOST_PAIRS {
            held.past = true;
            continue;
        }
        if !held.values.contains(&value) {
            held.values.push(value);
        }
        held.sure = sure;
    }
    held
}

/// Notes `arg` as config the line gives that is not read.
///
/// It is not noted when one is noted already.
fn note_unread(found: &mut Environment, arg: &Arg) {
    if found.unread.is_none() {
        found.unread = Some(arg.clone());
    }
}

/// Returns the indices of the `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>` pairs to read.
///
/// They are those below `GIT_CONFIG_COUNT`, or every pair the line sets when
/// it sets no count.
fn config_pair_indices(
    held: &BTreeMap<&str, HeldConfig<'_>>,
    found: &mut Environment,
) -> Vec<usize> {
    let values = |name: &str| held.get(name).map(|held| held.values.as_slice());
    let mut indices: Vec<usize> = Vec::new();
    if let Some(counts) = values(GIT_CONFIG_COUNT) {
        let mut most = 0;
        for count in counts {
            match count.known().and_then(pair_count) {
                Some(count) if count <= MOST_PAIRS => most = most.max(count),
                _ => note_unread(found, count),
            }
        }
        indices.extend(0..most);
    } else {
        indices = held
            .keys()
            .filter_map(|name| {
                name.strip_prefix("GIT_CONFIG_KEY_")
                    .or_else(|| name.strip_prefix("GIT_CONFIG_VALUE_"))
            })
            .filter_map(|index| index.parse().ok())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.len() > MOST_PAIRS {
            let named = Arg::Unknown(GIT_CONFIG_COUNT.to_string());
            note_unread(found, &named);
            indices.clear();
        }
    }
    indices
}

/// Adds the config of each key and value pair at `indices`, at most
/// [`MOST_PAIRS`] pairs.
///
/// Each key may go with each value; none the line gives is the key or value
/// the environment holds.
fn add_config_pairs(
    held: &BTreeMap<&str, HeldConfig<'_>>,
    indices: Vec<usize>,
    found: &mut Environment,
) {
    let values = |name: &str| held.get(name).map(|held| held.values.as_slice());
    let alternatives = |name: &str| -> Vec<Option<&Arg>> {
        values(name).map_or_else(
            || vec![None],
            |values| values.iter().map(|&v| Some(v)).collect(),
        )
    };
    let mut pairs = 0;
    'indices: for index in indices {
        let key_name = format!("GIT_CONFIG_KEY_{index}");
        let value_name = format!("GIT_CONFIG_VALUE_{index}");
        let (keys, values) = (alternatives(&key_name), alternatives(&value_name));
        for &key in &keys {
            for &value in &values {
                if pairs == MOST_PAIRS {
                    let named = Arg::Unknown(GIT_CONFIG_COUNT.to_string());
                    note_unread(found, &named);
                    break 'indices;
                }
                pairs += 1;
                let Some(written) = key.and_then(Arg::known) else {
                    let named = Arg::Unknown(key_name.clone());
                    note_unread(found, key.or(value).unwrap_or(&named));
                    continue;
                };
                match value.and_then(Arg::known) {
                    Some(text) => found.configs.push(format!("{written}={text}")),
                    None if harmless_key(&written.trim().to_ascii_lowercase()) => {}
                    None => {
                        let named = Arg::Unknown(value_name.clone());
                        note_unread(found, value.unwrap_or(&named));
                    }
                }
            }
        }
    }
}

/// What the line gives `GIT_TEMPLATE_DIR` where git runs.
struct TemplateVariable<'a> {
    /// Each value the line may have given it, the newest first.
    ///
    /// It goes back to the newest value the line surely gives. A value in a
    /// branch, a subshell, after `||`, or a command's own, does not hide the
    /// one before it.
    pub(super) values: Vec<&'a Arg>,
    /// Whether no value is sure, so the variable may be unset.
    unset: bool,
    /// Whether there are more values than are read one by one: any may be it.
    past: bool,
}

/// Returns the values `GIT_TEMPLATE_DIR` may hold for the `git clone` or `git init` of `unit`.
///
/// They are read as `GIT_SSH_COMMAND`'s are: every one the line may have given,
/// and one that surely follows hides those before it. At most [`MOST_PAIRS`]
/// are read.
fn template_variable(unit: &Unit) -> TemplateVariable<'_> {
    let mut found = TemplateVariable {
        values: Vec::new(),
        unset: true,
        past: false,
    };
    for GivenValue { value, sure, .. } in unit
        .argument_variables
        .newest_sure_first()
        .filter(|given| given.name == GIT_TEMPLATE_DIR)
    {
        if found.values.len() == MOST_PAIRS {
            found.past = true;
            break;
        }
        if !found.values.contains(&value) {
            found.values.push(value);
        }
        if sure {
            found.unset = false;
            break;
        }
    }
    found
}

/// Returns the value of the last `--template` a `git clone` or `git init` is given.
///
/// It comes with the word that gives it. Any prefix of the option counts
/// (`--templ=`). The value is joined with `=`, or is the word after. An empty
/// value is no template.
fn template_option(args: &[Arg]) -> Option<(Arg, Option<&Arg>)> {
    let mut found = None;
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let Some(text) = arg.known() else {
            // `--template=$DIR`: the value is dynamic.
            if let Some(value) = unit::unknown_joined(arg, |name| git_long(name, "template")) {
                found = Some((value, Some(arg)));
            }
            continue;
        };
        if text == "--" {
            break;
        }
        if !git_long(text, "template") {
            continue;
        }
        match text.split_once('=') {
            Some((_, value)) => found = Some((Arg::Known(value.to_string()), Some(arg))),
            None => {
                if let Some(value) = words.next() {
                    found = Some((value.clone(), Some(value)));
                }
            }
        }
    }
    found
}

/// Returns the value of an `init.templateDir` setting, as `-c` takes it.
///
/// The setting is `key=value`, with the key in any case.
fn template_config(config: &str) -> Option<&str> {
    let (key, value) = config.split_once('=')?;
    key.trim()
        .eq_ignore_ascii_case("init.templatedir")
        .then_some(value)
}

/// Returns how many pairs `GIT_CONFIG_COUNT` says git reads.
///
/// It is a number in decimal, and none for an empty value. It is `None` for
/// one git refuses.
fn pair_count(text: &str) -> Option<usize> {
    if text.is_empty() {
        return Some(0);
    }
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Returns the settings `GIT_CONFIG_PARAMETERS` holds, as git writes them.
///
/// Each is a single-quoted `'key=value'`, or `'key'='value'`, set apart by
/// spaces. A quote inside is written `'\''`, and `!` as `'\!'`. `None` for
/// text git would not read so, which the guard does not read either.
fn parameters(text: &str) -> Option<Vec<String>> {
    let mut configs = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if rest.is_empty() {
            return Some(configs);
        }
        let (key, after) = quoted(rest)?;
        rest = after;
        match rest.strip_prefix('=') {
            Some(after) => {
                let (value, after) = quoted(after)?;
                configs.push(format!("{key}={value}"));
                rest = after;
            }
            None => configs.push(key),
        }
        if !rest.is_empty() && !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            return None;
        }
    }
}

/// Returns one single-quoted word at the start of `text`, and what follows it.
///
/// The word is read as git's `sq_dequote` reads it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('\'')?;
    let mut word = String::new();
    loop {
        let end = rest.find('\'')?;
        word.push_str(&rest[..end]);
        rest = &rest[end + 1..];
        match rest.as_bytes() {
            [b'\\', quote @ (b'\'' | b'!'), b'\'', ..] => {
                word.push(char::from(*quote));
                rest = &rest[3..];
            }
            _ => return Some((word, rest)),
        }
    }
}

/// Returns whether a dynamic setting surely sets a key git never runs.
///
/// Such a key is one whose value git never runs, reads a file from or takes
/// a command from (see [`harmless_key`]). Two things must hold:
/// - the key is written out in full before the `=`, as in `-c
///   "user.name=$NAME"` or `--config-env user.email=EMAIL`;
/// - the word stays one word when it runs.
///
/// One that splits (`-c user.name=$NAME`, cmd's `%NAME%`) may hand git more
/// of its own options (`-c alias.st=!cmd`), or another subcommand.
pub(super) fn harmless_setting(setting: &Unread<'_>, shell: Shell) -> bool {
    if may_split(setting.arg, shell) {
        return false;
    }
    let start = match setting.arg.known() {
        Some(text) => Some(text.to_string()),
        None => unknown_start(setting.arg, shell),
    };
    start
        .as_deref()
        .and_then(|start| start.strip_prefix(setting.prefix))
        .and_then(|start| start.split_once('='))
        .is_some_and(|(key, _)| harmless_key(&key.to_ascii_lowercase()))
}

/// Returns whether `key`, in lower case, has a value git only records or shows.
///
/// See [`HARMLESS_KEYS`] and [`HARMLESS_SECTIONS`].
fn harmless_key(key: &str) -> bool {
    HARMLESS_KEYS.contains(&key)
        || HARMLESS_SECTIONS.iter().any(|section| {
            key.strip_prefix(section)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|name| !name.is_empty())
        })
}

/// git config keys whose value is a name or an address git only records.
///
/// git never runs it, reads a file from it or takes a command from it.
const HARMLESS_KEYS: [&str; 6] = [
    "user.name",
    "user.email",
    "author.name",
    "author.email",
    "committer.name",
    "committer.email",
];

/// git config sections whose every key is a colour or a hint.
///
/// Each is shown or not.
const HARMLESS_SECTIONS: [&str; 2] = ["color", "advice"];

/// The end of the key of a git config setting that names a file.
///
/// It is `.path`, in lower case, as `includeIf.<condition>.path` ends.
const PATH_KEY: &str = ".path";

/// Why git config from a file the workspace does not hold is unread code.
///
/// The same holds for a folder git looks for one in.
const GIT_CONFIG_FILE: &str = "takes git config from a file the guard does not read";

/// git config keys whose value git runs as a command.
const EXEC_CONFIG_KEYS: [&str; 11] = [
    "core.pager",
    "core.editor",
    "core.sshcommand",
    "core.fsmonitor",
    "core.hookspath",
    "core.askpass",
    "sequence.editor",
    "diff.external",
    "credential.helper",
    "gpg.program",
    "uploadpack.packobjectshook",
];

/// The keys of [`EXEC_CONFIG_KEYS`] whose whole value git hands to a shell.
///
/// git runs `core.askPass` and `gpg.program` as programs, with no shell, and
/// `core.hooksPath` names a folder.
const SHELL_CONFIG_KEYS: [&str; 7] = [
    "core.pager",
    "core.editor",
    "core.sshcommand",
    "core.fsmonitor",
    "sequence.editor",
    "diff.external",
    "uploadpack.packobjectshook",
];
