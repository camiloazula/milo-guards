//! What a line changes in the session it runs in.
//!
//! That covers environment variables, the places `$HOME` and `$PWD` stand for,
//! and drives. It also covers the hooks and defaults that run for every
//! command.

use std::collections::HashSet;

use tree_sitter::Node;

use super::blocks;
use super::locations::names_location;
use super::params::{Param, Params, NEW_ITEM, START_PROCESS};
use super::variables;
use super::PowerShellWalker;
use crate::launch;
use crate::path::WILDCARD_MATCHES_DOT;
use crate::powershell::node_kinds;
use crate::programs::zip_env_options::Names;
use crate::shell_startup;
use crate::unit::{self, Arg, Certainty, Split, Unit};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

/// The variables of the environment that name a place, here and in cmd. See
/// [`place_variable`] and `cmd::place`.
const PLACE_ENVIRONMENT: [&str; 13] = [
    "userprofile",
    "cd",
    "home",
    "temp",
    "tmp",
    "appdata",
    "localappdata",
    "systemroot",
    "windir",
    "systemdrive",
    "programfiles",
    "programfiles(x86)",
    "programdata",
];

/// The session's variables that name a place (see [`place_variable`]).
const PLACE_VARIABLES: [&str; 2] = ["home", "pwd"];

/// Which of the session's own drives a PowerShell word is on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Session {
    /// `Env:`, or the `Environment` provider.
    Environment = 0,
    /// `Variable:`, or the `Variable` provider.
    Variables = 1,
}

impl Session {
    const BOTH: [Self; 2] = [Self::Environment, Self::Variables];

    /// The items of the drive that name a place.
    fn places(self) -> &'static [&'static str] {
        match self {
            Self::Environment => &PLACE_ENVIRONMENT,
            Self::Variables => &PLACE_VARIABLES,
        }
    }
}

/// The place variables a line changes through the session's drives. Each
/// drive's are changed all at once (see [`PowerShellWalker::session_changes`]).
#[derive(Default)]
struct SessionChanges {
    /// Whether every one of a drive's has been changed.
    all: [bool; 2],
}

impl SessionChanges {
    /// Note that the line may change any item of `drive`.
    pub(super) fn all(&mut self, split: &mut Split, drive: Session) {
        if !self.all[drive as usize] {
            self.all[drive as usize] = true;
            for place in drive.places() {
                reassign(split, drive, place);
            }
        }
    }

    /// Note that the line changes the item `name` (lower case) of `drive`.
    ///
    /// That is the place it names, or each a wildcard in it matches. A name
    /// that holds a separator (`Env:\\a\\..\\TEMP`), or none at all (the drive
    /// itself), may be any.
    pub(super) fn name(&mut self, split: &mut Split, drive: Session, name: &str) {
        if self.all[drive as usize] {
            return;
        }
        let name = name.trim_end_matches(['\\', '/']);
        if name.is_empty() || name.contains(['\\', '/']) {
            self.all(split, drive);
            return;
        }
        let pattern = glob::has_wildcard(name);
        for place in drive.places() {
            if *place == name
                || (pattern && glob::matches(name, place, Flavour::Windows, WILDCARD_MATCHES_DOT))
            {
                reassign(split, drive, place);
            }
        }
    }
}

/// Note that the line changes the item `name` of `drive`. It is noted by the
/// name its reads ask for (`env:temp`, `home`).
fn reassign(split: &mut Split, drive: Session, name: &str) {
    match drive {
        Session::Environment => split.reassign(&format!("env:{name}")),
        Session::Variables => split.reassign(name),
    }
}

/// How an item or content cmdlet changes the items its words name (see
/// [`PowerShellWalker::session_changes`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemChange {
    /// `Set-Item`, `Set-Content` and `Add-Content`: the first position is
    /// the item and the second its value.
    Sets,
    /// `Rename-Item`, `Copy-Item` and `Move-Item`: every position is an
    /// item or its new name.
    Moves,
    /// `New-Item`, `Remove-Item`, `Clear-Item` and `Clear-Content`: every
    /// position is an item.
    Other,
}

impl ItemChange {
    fn of(key: &str) -> Option<Self> {
        Some(match key {
            "set-item" | "set-content" | "add-content" => Self::Sets,
            "rename-item" | "copy-item" | "move-item" => Self::Moves,
            "new-item" | "remove-item" | "clear-item" | "clear-content" => Self::Other,
            _ => return None,
        })
    }

    /// The words of `args` that may name an item.
    ///
    /// They are the values of the parameters that name one, and the positions.
    /// A dynamic value that a `Set-Item` sets (`Set-Item Env:FOO $x`) is left
    /// out. A splat may bind any.
    pub(super) fn words(self, args: &[Arg]) -> Vec<Arg> {
        let params = Params::read(args);
        let named = params.values(&["path", "literalpath", "destination", "name", "newname"]);
        let path_named = !params.values(&["path", "literalpath"]).is_empty();
        let mut words: Vec<Arg> = named.into_iter().cloned().collect();
        for (at, arg) in params.positional.iter().enumerate() {
            let value = self == Self::Sets && (path_named || at > 0);
            if !value || arg.known().is_some() {
                words.push((*arg).clone());
            }
        }
        words.extend(
            args.iter()
                .filter(|arg| arg.text().starts_with('@') && arg.known().is_none())
                .cloned(),
        );
        words
    }
}

/// The session's drive the word `word` names a path on, quoted or not.
///
/// The drive is `Env:` or `Variable:`, or its provider by its own name
/// (`Environment::PATH`, `Microsoft.PowerShell.Core\Variable::x`). With it
/// comes the item's name on it, in lower case. The name is empty for the
/// drive itself (`Env:`, `env:\`).
pub(super) fn session_drive(word: &str) -> Option<(Session, String)> {
    if !word.contains(':') {
        return None;
    }
    let word = word.trim_matches(['"', '\'']).to_ascii_lowercase();
    let (head, rest) = match word.split_once("::") {
        Some((qualifier, rest)) => (qualifier.rsplit('\\').next().unwrap_or(qualifier), rest),
        None => word.split_once(':')?,
    };
    let name = rest.trim_start_matches(['\\', '/']).to_string();
    match head {
        "env" | "environment" => Some((Session::Environment, name)),
        "variable" => Some((Session::Variables, name)),
        _ => None,
    }
}

/// The place a variable names, by its lower-case name without `$`.
///
/// The place is the home directory, the working directory, or the folders
/// `env:` names.
pub(super) fn place_variable(name: &str) -> Option<&'static str> {
    Some(match name {
        "home" | "env:userprofile" | "env:home" => "~",
        "pwd" => ".",
        "env:temp" | "env:tmp" => "~\\AppData\\Local\\Temp",
        "env:appdata" => "~\\AppData\\Roaming",
        "env:localappdata" => "~\\AppData\\Local",
        "env:systemroot" | "env:windir" => "C:\\Windows",
        "env:programfiles" => "C:\\Program Files",
        "env:programdata" => "C:\\ProgramData",
        _ => return None,
    })
}

impl PowerShellWalker<'_> {
    /// Read an assignment to an environment variable, like `$env:TF_CLI_ARGS =
    /// '-destroy'`.
    ///
    /// Terraform reads that value as arguments of its command, in any later
    /// line that runs it. Likewise `zip` reads `$env:ZIPOPT` (and `$env:ZIP`)
    /// as options. A value that is not a plain `=` of a string written out
    /// (`+=`, a variable) is dynamic.
    pub(super) fn env_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.named_child(0) else {
            return;
        };
        let Some(name) = env_variable_name(unit::text(&left, self.source).trim()) else {
            return;
        };
        let zip = name.eq_ignore_ascii_case("ZIPOPT") || name.eq_ignore_ascii_case("ZIP");
        let node_options = name.eq_ignore_ascii_case("NODE_OPTIONS");
        let terraform = unit::argument_variable(name);
        let startup = shell_startup::named_file(name);
        // `${env:BASH_FUNC_f%%} = '() { … }'`: a function a bash the line
        // starts defines.
        let function = shell_startup::function_variable(name, Names::Folded);
        if !zip && !node_options && terraform.is_none() && !startup && !function {
            return;
        }
        let name = name.to_string();
        let value = self.env_value(node, left, terraform.as_deref(), startup || function);
        if let Some(name) = &terraform {
            self.split
                .note_ruby_pwd(name, unit::text(&node, self.source));
        }
        // `$env:BASH_ENV = 'x.sh'`: a bash the line starts runs the file
        // first.
        if startup || function {
            shell_startup::environment(self.split, Some(&name), value, self.depth);
            return;
        }
        match terraform {
            Some(name) => self.split.note_argument_variable(name, value),
            // `$env:NODE_OPTIONS='--require ./x.js'`: every node a later
            // program starts loads it first.
            None if node_options => self.split.add_node_option(value),
            None => {
                let sure = self.split.surely_runs_here();
                self.split
                    .set_zip_variable(&name, &value, Names::Folded, Certainty::of(sure));
            }
        }
    }

    /// The value `$env:NAME = …` gives the variable.
    ///
    /// The assignment is `node`, and `left` is its name. The value is known
    /// only for a plain `=` of a string written out.
    ///
    /// `terraform` is the name the variable has for the programs that read
    /// it as arguments. A `$null` is kept when it `removes` the variable
    /// from a shell's startup, or from a program that runs it as a command.
    fn env_value(
        &self,
        node: Node<'_>,
        left: Node<'_>,
        terraform: Option<&str>,
        removes: bool,
    ) -> Arg {
        let right = node.child_by_field_name("value");
        let plain = right.is_some_and(|right| {
            self.source
                .get(left.end_byte()..right.start_byte())
                .is_some_and(|between| between.trim() == "=")
        });
        match right {
            Some(right) if plain => {
                let right = string_or_innermost(right);
                match self.expr(right) {
                    // A `~` a string starts with is a folder of that name,
                    // not the home directory, which PowerShell does not
                    // expand in a string (`$env:GIT_CONFIG_GLOBAL =
                    // '~\.gitconfig'`).
                    Arg::Known(text)
                        if right.kind() == node_kinds::STRING_LITERAL
                            && terraform
                                .is_some_and(|name| unit::SETTINGS_VARIABLES.contains(&name))
                            && unit::text(&right, self.source)
                                .trim_start_matches(['\'', '"', '@'])
                                .starts_with('~') =>
                    {
                        Arg::Known(format!(".\\{text}"))
                    }
                    known @ Arg::Known(_) if right.kind() == node_kinds::STRING_LITERAL => known,
                    // `$env:BASH_ENV = $null` removes the variable, and so
                    // does `$env:PAGER = $null` (a command a program runs).
                    Arg::Null
                        if removes
                            || terraform
                                .is_some_and(|name| launch::command_variable(name).is_some()) =>
                    {
                        Arg::Null
                    }
                    _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
                }
            }
            _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
        }
    }

    /// `Set-Item env:TF_CLI_ARGS …`, `New-Item -Path Env:\TF_CLI_ARGS_apply …`.
    ///
    /// These set a variable terraform reads as arguments to a value the guard
    /// does not read. So a later `terraform apply` is dynamic. The same holds
    /// for `env:ZIPOPT` and `env:ZIP` for `zip`. A wildcard in the name may
    /// match one.
    ///
    /// These may match any of them:
    /// - a name with a wildcard;
    /// - the name an item takes from a rename, a copy or a move of an `Env:`
    ///   item (`Rename-Item Env:FOO npm_config_call`);
    /// - a plain name after the line may have gone to the `Env:` drive
    ///   (`cd Env:; Set-Item npm_config_call …`).
    ///
    /// On the drive itself, `New-Item` makes the item `-Name` names
    /// (`New-Item -Path Env: -Name BASH_ENV`).
    pub(super) fn env_item(&mut self, key: &str, args: &[Arg]) {
        let names = matches!(key, "set-item" | "new-item" | "set-content" | "add-content");
        let moves = matches!(key, "rename-item" | "copy-item" | "move-item");
        if !names && !moves {
            return;
        }
        let on_env = args.iter().any(|arg| {
            let lower = arg.text().trim_matches(['"', '\'']).to_ascii_lowercase();
            lower.starts_with("env:") || lower.contains(":env:")
        });
        // A plain word is a name on `Env:` when the cmdlet moves an item of
        // it (the new name) or the line may be there.
        let plain = (moves && on_env) || self.env_location;
        let rest = |lower: &str| {
            lower
                .strip_prefix("env:")
                .or_else(|| lower.split_once(":env:").map(|(_, rest)| rest))
                .map(|rest| rest.trim_start_matches(['\\', '/']).to_string())
        };
        // `New-Item -Path Env: -Name BASH_ENV`: on the drive itself, the
        // item `-Name` names.
        let mut named = Vec::new();
        if key == "new-item"
            && args.iter().any(|arg| {
                let lower = arg.text().trim_matches(['"', '\'']).to_ascii_lowercase();
                rest(&lower).is_some_and(|rest| rest.is_empty())
            })
        {
            let params = Params::cmdlet(args, &NEW_ITEM);
            named.extend(params.values(&["name"]));
        }
        let words = args.iter().map(|arg| (arg, false));
        for (arg, given) in words.chain(named.into_iter().map(|arg| (arg, true))) {
            let text = arg.text();
            let lower = text.trim_matches(['"', '\'']).to_ascii_lowercase();
            let name = match rest(&lower) {
                Some(rest) => rest,
                None if (plain || given) && !text.starts_with('-') => lower.clone(),
                None => continue,
            };
            let name = name.as_str();
            let value = Arg::Unknown(text.to_string());
            let spelled = if arg.known().is_none() {
                NameKnown::OnlyWhenRun
            } else {
                NameKnown::Written
            };
            self.env_name_unread(name, spelled, &value, Shells::Started);
        }
    }

    /// Note that a variable whose value the guard does not read is set to `value`.
    ///
    /// It is set by `Set-Item`, `New-Item` or a table of `Start-Process`. The
    /// name is written `name`, which may be a wildcard. Or it is dynamic
    /// (`NameKnown::OnlyWhenRun`), and any variable may be it. The file a shell
    /// runs first (`BASH_ENV`) is noted for every shell the line starts when
    /// `shells` is `Started`.
    fn env_name_unread(&mut self, name: &str, spelled: NameKnown, value: &Arg, shells: Shells) {
        let unknown = spelled == NameKnown::OnlyWhenRun;
        let startup = shells == Shells::Started;
        let pattern = name.contains(['*', '?', '[']);
        let is = |special: &str| {
            unknown
                || special.eq_ignore_ascii_case(name)
                || (pattern && glob::matches(name, special, Flavour::Windows, WILDCARD_MATCHES_DOT))
        };
        let mut argument = unit::argument_variable(name);
        if argument.is_none() && (unknown || pattern) {
            argument = Some("TF_CLI_ARGS".to_string());
        }
        if let Some(name) = argument {
            self.split.note_argument_variable(name, value.clone());
        }
        if is("npm_config_call") && !unit::npm_call(name) {
            self.split
                .note_argument_variable("npm_config_call".to_string(), value.clone());
        }
        // A dynamic name may be the config git reads.
        if is(unit::GIT_CONFIG_PARAMETERS)
            && !unit::GIT_CONFIG_PARAMETERS.eq_ignore_ascii_case(name)
        {
            self.split
                .note_argument_variable(unit::GIT_CONFIG_PARAMETERS.to_string(), value.clone());
        }
        if is("NODE_OPTIONS") {
            self.split.add_node_option(value.clone());
        }
        // `Set-Item Env:BASH_ENV x.sh`: a bash the line starts runs the
        // file first.
        for variable in ["BASH_ENV", shell_startup::SH_ENV] {
            if startup && is(variable) {
                shell_startup::environment(self.split, Some(variable), value.clone(), self.depth);
            }
        }
        // `Set-Item Env:BASH_FUNC_f%% …`: a function a bash it starts
        // defines, of a body the guard does not read (a wildcard may match
        // the name of one).
        if startup
            && (shell_startup::function_variable(name, Names::Folded)
                || (pattern && is("BASH_FUNC_f%%")))
        {
            let name = if pattern { "BASH_FUNC_f%%" } else { name };
            shell_startup::environment(self.split, Some(name), value.clone(), self.depth);
        }
        for zip in ["ZIPOPT", "ZIP"] {
            if is(zip) {
                let sure = self.split.surely_runs_here();
                self.split
                    .set_zip_variable(zip, value, Names::Folded, Certainty::of(sure));
            }
        }
    }

    /// `Start-Process bash -Environment @{ BASH_ENV = 'x.sh' }` (PowerShell 7.4).
    ///
    /// The program it starts runs with the variables of the table set. So a
    /// `BASH_ENV` or `ENV` among them names a file the shell it starts runs
    /// first, for that program alone (see [`shell_startup::entry`]). A table
    /// not written out, and a dynamic key, may set `BASH_ENV`.
    pub(super) fn start_environment(&mut self, node: Node<'_>, unit: &mut Unit) {
        let set = self.environment_given(node);
        // `NODE_OPTIONS` is node's. The program it starts is judged by it when
        // it is node, a runner that starts it, or a shell or a wrapper that
        // starts programs. So is a dynamic program.
        let starts_node = launch::starts_node(unit);
        for (name, value) in set {
            // The program it starts reads the others from its environment too
            // (`TF_CLI_ARGS`, `ZIPOPT`, a command a variable names). A dynamic
            // name may be any of them.
            match &name {
                Some(name) if !starts_node && name.eq_ignore_ascii_case("NODE_OPTIONS") => {}
                Some(name) if !shell_startup::named_file(name) => {
                    self.split
                        .note_variable(name, value.clone(), Names::Folded, self.depth);
                }
                Some(_) => {}
                None => self.env_name_unread("", NameKnown::OnlyWhenRun, &value, Shells::Left),
            }
            if let Some(entry) = shell_startup::entry(self.split, name.as_deref(), value) {
                if !shell_startup::push(&mut unit.startup, entry.clone()) {
                    self.split.add_startup(entry);
                }
            }
        }
    }

    /// The variables the `-Environment` of `Start-Process` gives. Each is a
    /// name and a value. The name is `None` when it is dynamic.
    fn environment_given(&self, node: Node<'_>) -> Vec<(Option<String>, Arg)> {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return Vec::new();
        };
        let mut cursor = elements.walk();
        let words: Vec<Node<'_>> = elements
            .named_children(&mut cursor)
            .filter(|word| {
                !matches!(
                    word.kind(),
                    node_kinds::COMMAND_ARGUMENT_SEP | node_kinds::COMMENT
                )
            })
            .collect();
        let mut set = Vec::new();
        for (at, word) in words.iter().enumerate() {
            if word.kind() != node_kinds::COMMAND_PARAMETER {
                continue;
            }
            let typed = unit::text(word, self.source)
                .trim_start_matches('-')
                .trim_end_matches(':')
                .to_ascii_lowercase();
            if Param::resolve(&typed, &START_PROCESS)
                .is_none_or(|param| param.name != "environment")
            {
                continue;
            }
            let Some(&value) = words.get(at + 1) else {
                continue;
            };
            let table = blocks::unwrap(value);
            let body = (table.kind() == node_kinds::HASH_LITERAL_EXPRESSION)
                .then(|| table.named_child(0))
                .flatten();
            let Some(body) = body else {
                if table.kind() != node_kinds::HASH_LITERAL_EXPRESSION {
                    set.push((
                        None,
                        Arg::Unknown(unit::text(&value, self.source).to_string()),
                    ));
                }
                continue;
            };
            self.table_entries(body, &mut set);
        }
        set
    }

    /// Add each entry of the hash table whose entries are `body` to `set`. They
    /// are added as [`Self::environment_given`] gives them.
    fn table_entries(&self, body: Node<'_>, set: &mut Vec<(Option<String>, Arg)>) {
        let mut cursor = body.walk();
        for entry in body.named_children(&mut cursor) {
            let mut cursor = entry.walk();
            let parts: Vec<Node<'_>> = entry.named_children(&mut cursor).collect();
            let key = parts.first().and_then(|key| key.named_child(0));
            let name = key.and_then(|key| match key.kind() {
                node_kinds::SIMPLE_NAME => Some(unit::text(&key, self.source).to_string()),
                _ => blocks::plain_text(blocks::unwrap(key), self.source),
            });
            let value = parts.last().filter(|value| {
                entry.kind() == node_kinds::HASH_ENTRY && value.kind() != node_kinds::KEY_EXPRESSION
            });
            let value = match value {
                Some(value) => self.environment_value(*value),
                None => Arg::Unknown(unit::text(&entry, self.source).to_string()),
            };
            set.push((name, value));
        }
    }

    /// Read which place variables the line may change through the session's drives.
    ///
    /// This is read before any of the line's paths. For example, `Set-Item
    /// Env:TEMP ~`, `Remove-Item Env:TEMP` and `cd Env:; Set-Item TEMP ~`
    /// change `$env:TEMP`. And `Set-Item Variable:HOME C:\x` changes `$HOME`.
    /// So each is then dynamic (see `Split::reassign`), here and in a cmd the
    /// line starts.
    ///
    /// Each word is read as the walk reads it, with its escapes and quotes
    /// taken off (`` Env`:TEMP ``, a here-string). It is read only where a
    /// cmdlet changes an item. That is the paths and names of an item or
    /// content cmdlet, and what the stages before it in its pipeline hand it.
    /// A read (`Test-Path Env:CI`, `Get-ChildItem Env:`) changes nothing.
    ///
    /// What each word changes:
    /// - a name written out changes that variable;
    /// - a wildcard changes each it matches;
    /// - a dynamic word may be on either drive and change any.
    ///
    /// A plain name is an item of a drive when the line may have gone there
    /// (`cd Env:`). It is one too when the cmdlet moves an item of it
    /// (`Rename-Item Env:FOO TEMP`). A location cmdlet's folder on one of
    /// them puts the line there. There a plain name may also set what a
    /// program reads as its arguments (see [`PowerShellWalker::env_item`]).
    pub(super) fn session_changes(&mut self, root: Node<'_>) {
        let mut commands = Vec::new();
        let mut chains = Vec::new();
        unit::for_each_node(root, |node| match node.kind() {
            node_kinds::COMMAND => commands.push(node),
            node_kinds::PIPELINE_CHAIN => chains.push(node),
            _ => {}
        });
        let mut location = [false; 2];
        let (mut changes, changing) = self.item_changes(commands, &mut location);
        self.add_listed_changes(chains, &changing, &mut changes);
        let mut changed = SessionChanges::default();
        for (words, moves) in &changes {
            self.note_item_change(&mut changed, words, *moves, location);
        }
        self.env_location = location[Session::Environment as usize];
        self.variable_location = location[Session::Variables as usize];
    }

    /// Each item cmdlet's words that may name an item, and whether it moves
    /// one.
    ///
    /// It also gives the item cmdlets by node, for the stages before them.
    ///
    /// A location cmdlet's folder on a session drive marks the drive in
    /// `location`.
    fn item_changes(
        &mut self,
        commands: Vec<Node<'_>>,
        location: &mut [bool; 2],
    ) -> (Vec<(Vec<Arg>, bool)>, HashSet<usize>) {
        // Each item cmdlet's words that may name an item, and whether it
        // moves one.
        let mut changes: Vec<(Vec<Arg>, bool)> = Vec::new();
        // The item cmdlets, by node, for the stages before them.
        let mut changing = HashSet::new();
        for node in commands {
            for key in self.session_keys(node) {
                if names_location(&key) {
                    for arg in self.plain_args(node, Some(&key)) {
                        if let Some((drive, _)) = arg.known().and_then(session_drive) {
                            location[drive as usize] = true;
                        }
                    }
                    continue;
                }
                let Some(shape) = ItemChange::of(&key) else {
                    continue;
                };
                let args = self.plain_args(node, Some(&key));
                changes.push((shape.words(&args), shape == ItemChange::Moves));
                changing.insert(node.id());
            }
        }
        (changes, changing)
    }

    /// Notes in `changed` what an item cmdlet's `words` change. A plain name
    /// is an item of each drive the line may be on (`location`), or of one
    /// the cmdlet `moves` an item of.
    fn note_item_change(
        &mut self,
        changed: &mut SessionChanges,
        words: &[Arg],
        moves: bool,
        location: [bool; 2],
    ) {
        let on = |drive: Session| {
            words.iter().any(|word| {
                word.known()
                    .and_then(session_drive)
                    .is_some_and(|(on, _)| on == drive)
            })
        };
        let plain: Vec<Session> = Session::BOTH
            .into_iter()
            .filter(|&drive| location[drive as usize] || (moves && on(drive)))
            .collect();
        for word in words {
            let Some(text) = word.known() else {
                for drive in Session::BOTH {
                    changed.all(self.split, drive);
                }
                continue;
            };
            match session_drive(text) {
                Some((drive, name)) => changed.name(self.split, drive, &name),
                // A plain name, not a path that goes elsewhere (`~\\x`,
                // `..\\x`): the drives hold no folders.
                None if !plain.is_empty() => {
                    let name = text.to_ascii_lowercase();
                    let name = name
                        .strip_prefix(".\\")
                        .or_else(|| name.strip_prefix("./"))
                        .unwrap_or(&name);
                    if !name.contains([':', '\\', '/']) && !name.starts_with('~') {
                        for &drive in &plain {
                            changed.name(self.split, drive, name);
                        }
                    }
                }
                None => {}
            }
        }
    }

    /// Add what each listing before an item cmdlet names, as what that cmdlet
    /// changes.
    ///
    /// The listing is in the same pipeline, and what it names is written out.
    /// An example is `Get-ChildItem Env:TE* | Remove-Item`. The `changing` map
    /// holds the item cmdlets by node.
    fn add_listed_changes(
        &mut self,
        chains: Vec<Node<'_>>,
        changing: &HashSet<usize>,
        changes: &mut Vec<(Vec<Arg>, bool)>,
    ) {
        for chain in chains {
            let mut cursor = chain.walk();
            let stages: Vec<Node<'_>> = chain
                .named_children(&mut cursor)
                .filter(|stage| stage.kind() == node_kinds::COMMAND)
                .collect();
            let Some(last) = stages
                .iter()
                .rposition(|stage| changing.contains(&stage.id()))
            else {
                continue;
            };
            for &stage in &stages[..last] {
                let key = self.command_key(stage);
                let args = self.plain_args(stage, key.as_deref());
                let words = Params::read(&args)
                    .positional
                    .into_iter()
                    .filter(|arg| arg.known().is_some())
                    .cloned()
                    .collect();
                changes.push((words, false));
            }
        }
    }

    /// The keys of the commands that `node` may run.
    ///
    /// These are its own, and each the line sets its name to stand for (see
    /// [`PowerShellWalker::readings`]).
    pub(super) fn session_keys(&mut self, node: Node<'_>) -> Vec<String> {
        let Some(name) = node.child_by_field_name("command_name") else {
            return Vec::new();
        };
        let program = self.name(name);
        let Some(program) = program.known() else {
            return Vec::new();
        };
        let mut keys = vec![unit::key(program, Shell::PowerShell)];
        let aliases = self.split.powershell_aliases_mut();
        if !aliases.is_empty() && !aliases.exhausted() {
            let resolved = aliases.resolve(program);
            keys.extend(
                resolved
                    .commands
                    .iter()
                    .map(|command| unit::key(command, Shell::PowerShell)),
            );
        }
        keys
    }

    /// Whether a chain of members, items and calls names a hook as text.
    ///
    /// The name may be an item (`….psobject.Properties['CommandNotFoundAction']`)
    /// or an argument of a call (`….GetProperty('CommandNotFoundAction')`).
    /// The object it is reached from may be the session's `InvokeCommand`,
    /// whatever it is written as.
    ///
    /// What each link of the chain gives is kept for the line. Every call in
    /// a chain asks it of the chain before it. Read again at each,
    /// `$PSDefaultParameterValues.Add(1, $b)` followed by `.Add(1, $b)`
    /// repeated took time that grows with the square of the chain. That is
    /// up to the depth a tree may have.
    pub(super) fn names_hook(&mut self, node: Node<'_>) -> bool {
        let mut passed = Vec::new();
        let mut at = blocks::unwrap(node);
        let found = loop {
            if passed.len() >= unit::MAX_TREE_DEPTH {
                break false;
            }
            if let Some(&known) = self.hooks_named.get(&at.id()) {
                break known;
            }
            passed.push(at.id());
            match blocks::hook_link(at, self.source) {
                (true, _) => break true,
                (false, Some(object)) => at = object,
                (false, None) => break false,
            }
        };
        self.hooks_named
            .extend(passed.into_iter().map(|id| (id, found)));
        found
    }

    /// [`variables::root_is`], with the variable each link starts at kept for the line.
    ///
    /// Every call in a chain asks it of the chain before it. Walked down
    /// again at each, a chain of calls on `$PSDefaultParameterValues` took
    /// time that grows with its square, up to the depth a tree may have.
    pub(super) fn root_is(&mut self, node: Node<'_>, name: &str) -> bool {
        if !variables::starts_as(node, self.source, name) {
            return false;
        }
        let mut passed = Vec::new();
        let mut at = node;
        let found = loop {
            if passed.len() >= unit::MAX_TREE_DEPTH {
                break None;
            }
            if let Some(known) = self.roots.get(&at.id()) {
                break known.clone();
            }
            passed.push(at.id());
            match variables::root_link(at, self.source) {
                Ok(next) => at = next,
                Err(found) => break found,
            }
        };
        let is = found.as_deref() == Some(name);
        self.roots
            .extend(passed.into_iter().map(|id| (id, found.clone())));
        is
    }

    /// Whether an assignment sets a session member that may be a hook.
    ///
    /// Examples are `$ExecutionContext.InvokeCommand.$h = $b` and
    /// `….psobject.Properties[…] .Value = $b`. A member of the session set by a
    /// way the guard cannot name may be a hook, whose block runs for every
    /// command. A hook named as text
    /// (`$x.psobject.Properties['CommandNotFoundAction'].Value = $b`) is the
    /// hook on any object. The answer is true when the assignment sets such a
    /// hook, whose block runs later.
    pub(super) fn session_member(&mut self, node: Node<'_>) -> bool {
        let Some(target) = blocks::assigned_target(node) else {
            return false;
        };
        if self.variables.reaches_session(target, self.source) {
            self.split.problem(
                Rule::Unknown,
                "sets a member of the session only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        if !self.names_hook(target) {
            return false;
        }
        if !node
            .child_by_field_name("value")
            .is_some_and(blocks::written)
        {
            self.split.problem(
                Rule::Unknown,
                "sets a hook that runs a script block only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        true
    }

    /// Whether an assignment sets `$PSDefaultParameterValues` or one of its
    /// entries.
    ///
    /// The entries give a command a parameter it runs with. A block for
    /// `Invoke-Command:ScriptBlock` runs where the command does. A value that
    /// may be a dynamic block is unknown. The exception is when its key is
    /// written out and names a parameter that never takes one (see
    /// [`blocks::plain_default`]).
    pub(super) fn sets_defaults(&mut self, node: Node<'_>) -> bool {
        let Some(left) = node.named_child(0) else {
            return false;
        };
        let defaults = self.root_is(left, "psdefaultparametervalues");
        let unread = || {
            let Some(value) = node.child_by_field_name("value") else {
                return true;
            };
            // `$PSDefaultParameterValues['*:Encoding'] = $enc`
            if let Some(key) = blocks::assigned_key(left) {
                return !blocks::plain_default(key, self.source)
                    && !self.variables.inert(value, self.source);
            }
            // `$PSDefaultParameterValues = @{ '*:Encoding' = $enc }`
            let table = blocks::unwrap(value);
            if table.kind() == node_kinds::HASH_LITERAL_EXPRESSION {
                let Some(body) = table.named_child(0) else {
                    return false;
                };
                let mut cursor = body.walk();
                let unread = body.named_children(&mut cursor).any(|entry| {
                    let mut cursor = entry.walk();
                    let parts: Vec<Node<'_>> = entry.named_children(&mut cursor).collect();
                    let key = parts.first().and_then(|key| key.named_child(0));
                    let value = parts
                        .last()
                        .filter(|value| value.kind() != node_kinds::KEY_EXPRESSION);
                    entry.kind() != node_kinds::HASH_ENTRY
                        || !value.is_some_and(|value| {
                            key.is_some_and(|key| blocks::plain_default(key, self.source))
                                || self.variables.inert(*value, self.source)
                        })
                });
                return unread;
            }
            !self.variables.inert(value, self.source)
        };
        self.split.note_sets_defaults(defaults);
        if defaults && unread() {
            self.split.problem(
                Rule::Unknown,
                "sets a default parameter value only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        defaults
    }

    /// Whether a method call adds an entry to `$PSDefaultParameterValues`.
    ///
    /// Such calls are `.Add(key, value)` and `.set_Item(key, value)`. As for an
    /// assignment (see [`Self::sets_defaults`]), a value that may be a dynamic
    /// block is unknown.
    pub(super) fn adds_default(&mut self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let Some(object) = children.first() else {
            return false;
        };
        if !self.root_is(*object, "psdefaultparametervalues") {
            return false;
        }
        let method = children
            .iter()
            .find(|child| child.kind() == node_kinds::MEMBER_NAME)
            .and_then(|member| blocks::called(*member, self.source));
        // A dynamic method may be one of them.
        self.split
            .note_sets_defaults(matches!(method.as_deref(), None | Some("add" | "set_item")));
        if !matches!(method.as_deref(), Some("add" | "set_item")) {
            return false;
        }
        let values = children
            .iter()
            .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
            .and_then(|list| list.named_child(0));
        let unread = values.is_some_and(|values| {
            let mut cursor = values.walk();
            let mut values = values.named_children(&mut cursor);
            // `.Add('*:Encoding', $enc)`
            if values
                .next()
                .is_some_and(|key| blocks::plain_default(key, self.source))
            {
                return false;
            }
            values.any(|value| !self.variables.inert(value, self.source))
        });
        if unread {
            self.split.problem(
                Rule::Unknown,
                "sets a default parameter value only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        true
    }
}

/// How the name of a variable is known.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NameKnown {
    /// Written out in the line.
    Written,
    /// Dynamic, so any variable may be it.
    OnlyWhenRun,
}

/// Whether a variable noted is also one the shells the line starts read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shells {
    /// The file a shell runs first is noted for every shell the line starts.
    Started,
    /// Only the variable itself is noted.
    Left,
}

/// The name of the environment variable `text`.
///
/// The `text` is a variable written `$env:X` or `${env:X}`. The answer is
/// `None` for another variable.
fn env_variable_name(text: &str) -> Option<&str> {
    let name = text
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| text.strip_prefix('$'))
        .unwrap_or(text);
    name.get(..4)
        .filter(|head| head.eq_ignore_ascii_case("env:"))
        .and_then(|_| name.get(4..))
}

/// The string literal `right` holds as its only child, at any depth. Otherwise
/// it is the innermost node of single children.
fn string_or_innermost(mut right: Node<'_>) -> Node<'_> {
    while right.kind() != node_kinds::STRING_LITERAL && right.named_child_count() == 1 {
        match right.named_child(0) {
            Some(only) => right = only,
            None => break,
        }
    }
    right
}
