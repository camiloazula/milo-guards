//! What a line changes in the session it runs in.
//!
//! It covers environment variables, the places `$HOME` and `$PWD` stand for,
//! drives, and the hooks and defaults that run for every command.

use std::collections::HashSet;

use tree_sitter::Node;

use super::blocks::{self, HookLink};
use super::locations::names_location;
use super::params::Params;
use super::variables;
use super::PowerShellWalker;
use crate::path::WILDCARD_MATCHES_DOT;
use crate::powershell::node_kinds;
use crate::unit::{self, Arg, Split};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

mod environment;

/// The environment variables that name a place, here and in cmd.
///
/// See [`place_variable`] and `cmd::place`.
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
    /// Names `Env:`, or the `Environment` provider.
    Environment = 0,
    /// Names `Variable:`, or the `Variable` provider.
    Variables = 1,
}

impl Session {
    const BOTH: [Self; 2] = [Self::Environment, Self::Variables];

    /// Returns the items of the drive that name a place.
    fn places(self) -> &'static [&'static str] {
        match self {
            Self::Environment => &PLACE_ENVIRONMENT,
            Self::Variables => &PLACE_VARIABLES,
        }
    }
}

/// The place variables a line changes through the session's drives.
///
/// Each drive's are changed all at once (see [`PowerShellWalker::session_changes`]).
#[derive(Default)]
struct SessionChanges {
    /// Whether every one of a drive's has been changed.
    all: [bool; 2],
}

impl SessionChanges {
    /// Notes that the line may change any item of `drive`.
    pub(super) fn all(&mut self, split: &mut Split, drive: Session) {
        if !self.all[drive as usize] {
            self.all[drive as usize] = true;
            for place in drive.places() {
                reassign(split, drive, place);
            }
        }
    }

    /// Notes that the line changes the item `name` (lower case) of `drive`.
    ///
    /// The item is the place it names, or each a wildcard in it matches. A name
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

/// Notes that the line changes the item `name` of `drive`.
///
/// It is noted by the name its reads ask for (`env:temp`, `home`).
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
    /// Marks `Set-Item`, `Set-Content` and `Add-Content`.
    ///
    /// The first position is the item and the second its value.
    Sets,
    /// Marks `Rename-Item`, `Copy-Item` and `Move-Item`.
    ///
    /// Every position is an item or its new name.
    Moves,
    /// Marks `New-Item`, `Remove-Item`, `Clear-Item` and `Clear-Content`.
    ///
    /// Every position is an item.
    Other,
}

/// The words of one item cmdlet that may name an item.
struct ChangedItems {
    /// The words that may name an item.
    words: Vec<Arg>,
    /// Whether the cmdlet moves an item (`Rename-Item`, `Copy-Item`, `Move-Item`).
    moves: bool,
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

    /// Returns the words of `args` that may name an item.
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

/// Returns the session's drive the word `word` names a path on, quoted or not.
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

/// Returns the place a variable names, by its lower-case name without `$`.
///
/// It is the home directory, the working directory, or the folders `env:` names.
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
    /// Reads which place variables the line may change through the session's drives.
    ///
    /// This is read before any of the line's paths. For example, `Set-Item
    /// Env:TEMP ~`, `Remove-Item Env:TEMP` and `cd Env:; Set-Item TEMP ~`
    /// change `$env:TEMP`. And `Set-Item Variable:HOME C:\x` changes `$HOME`.
    /// So each is then dynamic (see `Split::reassign`), here and in a cmd the
    /// line starts.
    ///
    /// Each word is read as the walk reads it, with its escapes and quotes
    /// taken off (`` Env`:TEMP ``, a here-string). It is read only where a
    /// cmdlet changes an item. Those words are the paths and names of an item
    /// or content cmdlet, and what the stages before it in its pipeline hand
    /// it. A read (`Test-Path Env:CI`, `Get-ChildItem Env:`) changes nothing.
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
        for change in &changes {
            self.note_item_change(&mut changed, &change.words, change.moves, location);
        }
        self.env_location = location[Session::Environment as usize];
        self.variable_location = location[Session::Variables as usize];
    }

    /// Returns each item cmdlet's words that may name an item, and whether it moves one.
    ///
    /// It also gives the item cmdlets by node, for the stages before them. A
    /// location cmdlet's folder on a session drive marks the drive in `location`.
    fn item_changes(
        &mut self,
        commands: Vec<Node<'_>>,
        location: &mut [bool; 2],
    ) -> (Vec<ChangedItems>, HashSet<usize>) {
        // Each item cmdlet's words that may name an item, and whether it
        // moves one.
        let mut changes: Vec<ChangedItems> = Vec::new();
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
                changes.push(ChangedItems {
                    words: shape.words(&args),
                    moves: shape == ItemChange::Moves,
                });
                changing.insert(node.id());
            }
        }
        (changes, changing)
    }

    /// Notes in `changed` what an item cmdlet's `words` change.
    ///
    /// A plain name is an item of each drive the line may be on (`location`),
    /// or of one the cmdlet `moves` an item of.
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

    /// Adds what each listing before an item cmdlet names, as the cmdlet's changes.
    ///
    /// The listing is in the same pipeline, and what it names is written out.
    /// An example is `Get-ChildItem Env:TE* | Remove-Item`. The `changing` map
    /// holds the item cmdlets by node.
    fn add_listed_changes(
        &mut self,
        chains: Vec<Node<'_>>,
        changing: &HashSet<usize>,
        changes: &mut Vec<ChangedItems>,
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
                changes.push(ChangedItems {
                    words,
                    moves: false,
                });
            }
        }
    }

    /// Returns the keys of the commands that `node` may run.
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
    /// What each link of the chain gives is kept for the line. Every call in a
    /// chain asks it of the chain before it. Read again at each,
    /// `$PSDefaultParameterValues.Add(1, $b)` followed by `.Add(1, $b)`
    /// repeated took time that grows with the square of the chain, up to the
    /// depth a tree may have.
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
                HookLink::NamesHook => break true,
                HookLink::Next(object) => at = object,
                HookLink::End => break false,
            }
        };
        self.hooks_named
            .extend(passed.into_iter().map(|id| (id, found)));
        found
    }

    /// Says whether `node` starts at `name`, as [`variables::root_is`] does.
    ///
    /// The variable each link starts at is kept for the line.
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

    /// Whether an assignment sets `$PSDefaultParameterValues` or one of its entries.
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
