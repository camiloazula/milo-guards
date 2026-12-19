//! Reading a command: its name, downloads, variables set and files read.
//!
//! It covers what it downloads, the variables it sets and the files it reads.

use super::blocks;
use tree_sitter::Node;

use super::{
    is_script_block, is_splat, named_variables, sets_by_name, variables, variables_set,
    PowerShellWalker, GET_VARIABLE_VALUES,
};
use crate::powershell::node_kinds;
use crate::programs::downloaders::DOWNLOADERS;
use crate::unit::{Arg, RunsIn, Stage};
use crate::{unit, Shell};

impl PowerShellWalker<'_> {
    /// Returns the units `node` runs, as their keys.
    ///
    /// The units are the program it names, and each command an alias the line
    /// sets may make that name run instead (see [`Self::readings`]). The keys
    /// let the walk know a `ForEach-Object` block or an event's.
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>) -> Vec<String> {
        let Some(name) = node.child_by_field_name("command_name") else {
            return Vec::new();
        };
        let program = self.name(name);
        let mut keys = Vec::new();
        for (at, program) in self.readings(&program, node).into_iter().enumerate() {
            // What an alias may run instead may not run at all. The name may
            // still be its own program: the alias may be set in a branch, or
            // refused, as a read-only built-in one is.
            let instead = usize::from(at > 0);
            keys.extend(self.with_branches(instead, |walker| {
                walker.reading(node, stage, program, at == 0)
            }));
        }
        keys
    }

    /// Whether the code under `node` downloads.
    ///
    /// It does through a download cmdlet, or a .NET call such as `(New-Object
    /// Net.WebClient).DownloadString(…)`.
    pub(super) fn downloads(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node(node, |inner| match inner.kind() {
            node_kinds::COMMAND => {
                if let Some(Arg::Known(name)) = inner
                    .child_by_field_name("command_name")
                    .map(|name| self.name(name))
                {
                    found |= DOWNLOADERS.contains(&unit::key(&name, Shell::PowerShell).as_str());
                }
            }
            // `(…).DownloadString('url')`, which the grammar reads as a member
            // and its call, or a member alone when it is an argument.
            node_kinds::INVOKATION_EXPRESSION | node_kinds::MEMBER_ACCESS => {
                let mut cursor = inner.walk();
                let member = inner
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == node_kinds::MEMBER_NAME)
                    .map(|member| unit::text(&member, self.source).to_ascii_lowercase());
                // `GetString` decodes bytes (`Encoding.GetString`) and
                // downloads nothing; `HttpClient.GetStringAsync` does.
                found |= member.is_some_and(|member| {
                    member.starts_with("download") || member == "getstringasync"
                });
            }
            _ => {}
        });
        found
    }

    /// Whether the action of a `Register-*Event` command is not a written-out
    /// block.
    ///
    /// A script block written out is one the walk reads where it stands.
    ///
    /// The action is the `-Action` parameter. Or, by position, it is the
    /// last of the parameters the command's names leave to be given by
    /// position. The docs give this order:
    ///
    /// - `Register-EngineEvent` takes its source, then its action;
    /// - `Register-ObjectEvent` the object, its event, the source, then the
    ///   action;
    /// - the others a class or query, the source, then the action.
    ///
    /// A splat (`@p`) may hold any of them.
    pub(super) fn action_unread(&self, node: Node<'_>, key: &str) -> bool {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return false;
        };
        let slots = event_slots(key);
        let mut bound = vec![false; slots.len()];
        let mut named_action = None;
        let mut positional = Vec::new();
        // What the next value belongs to, if a parameter takes it.
        let mut takes: Option<CmdletTakes> = None;
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            match element.kind() {
                node_kinds::COMMAND_ARGUMENT_SEP
                | node_kinds::COMMENT
                | node_kinds::REDIRECTION => continue,
                node_kinds::COMMAND_PARAMETER => {
                    let name = unit::text(&element, self.source)
                        .trim_start_matches('-')
                        .to_ascii_lowercase();
                    takes = parameter_takes(&name, slots, &mut bound);
                    continue;
                }
                _ => {}
            }
            if is_splat(element, self.source) {
                return true;
            }
            match takes.take() {
                Some(CmdletTakes::Action) => named_action = Some(self.block(element)),
                Some(CmdletTakes::Other) => {}
                None => positional.push(self.block(element)),
            }
        }
        if let Some(block) = named_action {
            return !block;
        }
        let place = bound.iter().filter(|bound| !**bound).count() - 1;
        positional.get(place).is_some_and(|block| !block)
    }

    /// Returns what the grammar says of an argument.
    ///
    /// It tells whether it is a block written out or a splat, and whether it
    /// follows a comma.
    pub(super) fn shape(&self, node: Node<'_>, joined: bool) -> blocks::Shape {
        blocks::Shape {
            block: self.block(node),
            splat: is_splat(node, self.source),
            joined,
            listing: self.holds.contains(&node.id()),
            plain: self.variables.inert(node, self.source),
        }
    }

    /// Whether `node` is a script block written out, or a variable holding one.
    ///
    /// The line sets the variable to the block before `node`.
    ///
    /// An example is `$sb = { … }; Invoke-Command $sb`. The block is read
    /// where it is written.
    pub(super) fn block(&self, node: Node<'_>) -> bool {
        is_script_block(node)
            || self.variables.held(node, self.source) == Some(variables::PowerShellHeld::Block)
    }

    /// Notes what each of `names` holds.
    ///
    /// It holds what the units from `first` on print, and what the variables
    /// `uses` hold.
    ///
    /// This is for the rule that follows a secret into a variable (`$k =
    /// Get-Content .env`).
    pub(super) fn hold(&mut self, names: &[String], first: usize, uses: Vec<String>) {
        let inside = first..self.split.next_unit();
        for name in names {
            self.split
                .assign_uses_from(name, inside.clone(), uses.clone());
        }
    }

    /// Returns the variables a command's arguments read (see [`variables`]).
    ///
    /// The cmdlet `Get-Variable` prints what the variables it names hold, so
    /// it reads them too. Given no name, or a wildcard, it prints every
    /// variable, which is any the line has set so far.
    pub(super) fn command_variables(
        &self,
        node: Node<'_>,
        key: Option<&str>,
        args: &[Arg],
    ) -> Vec<String> {
        let mut names = node
            .child_by_field_name("command_elements")
            .map(|elements| variables(elements, self.source))
            .unwrap_or_default();
        if matches!(key, Some("get-variable" | "gv")) {
            let given = named_variables(args, &["name"], GET_VARIABLE_VALUES);
            if given.is_empty() || given.iter().any(|name| unit::pattern(name)) {
                names.extend(
                    self.split
                        .substitution_assignments()
                        .iter()
                        .map(|one| one.name.clone()),
                );
            }
            names.extend(given);
        }
        names
    }

    /// Notes what the variables a command sets hold.
    ///
    /// The command is the unit at `at`.
    ///
    /// - For `-OutVariable` and `-PipelineVariable`, they hold what it
    ///   prints.
    /// - For `Set-Variable` and `New-Variable`, they hold what its value runs
    ///   and reads (`Set-Variable k (gc .env)`, `Set-Variable k $j`).
    ///
    /// What a pipeline hands them is followed by the rule (`sets` in
    /// `detect/send/trace.rs`).
    pub(super) fn sets_variables(&mut self, key: Option<&str>, at: usize) {
        let Some(unit) = self.split.unit(at) else {
            return;
        };
        let names = variables_set(key.unwrap_or_default(), &unit.args);
        if names.is_empty() {
            return;
        }
        let uses = if key.is_some_and(sets_by_name) {
            unit.variables()
        } else {
            Vec::new()
        };
        self.hold(&names, at, uses);
    }

    /// Reads `switch -File f`, whose lines are read as a `Get-Content` of `f`.
    ///
    /// The grammar keeps the file as text, so the command is read again from
    /// it. For example `"$HOME\.ssh\id_rsa"` is a string the reader resolves.
    /// It is read as a script one level deeper. That counts against the
    /// budget of what is read again.
    pub(super) fn switch_file(&mut self, condition: Node<'_>) {
        let Some(file) = condition
            .named_child(0)
            .filter(|child| child.kind() == node_kinds::SWITCH_FILENAME)
        else {
            return;
        };
        let text = unit::text(&file, self.source).trim();
        if text.is_empty() {
            return;
        }
        let command = format!("Get-Content {text}");
        unit::script_in(
            self.split,
            &command,
            Shell::PowerShell,
            self.depth + 1,
            RunsIn::ThisShell,
        );
    }
}

/// Returns the parameters of the `Register-*Event` cmdlet `key` given by position.
///
/// They are in order, each by its names. The action is the last.
fn event_slots(key: &str) -> &'static [&'static [&'static str]] {
    match key {
        "register-engineevent" => &[&["sourceidentifier"], &["action"]],
        "register-objectevent" => &[
            &["inputobject"],
            &["eventname"],
            &["sourceidentifier"],
            &["action"],
        ],
        "register-wmievent" => &[&["class", "query"], &["sourceidentifier"], &["action"]],
        _ => &[&["classname", "query"], &["sourceidentifier"], &["action"]],
    }
}

/// What a parameter of a `Register-*Event` command takes the next value as.
#[derive(Clone, Copy)]
enum CmdletTakes {
    /// The action.
    Action,
    /// The value of another parameter.
    Other,
}

/// Returns what a `Register-*Event` parameter `name` takes the next value as.
///
/// The positional parameters are `slots`. A positional one it names is marked
/// in `bound`. The answer is `None` when it takes no value the guard knows of.
fn parameter_takes(name: &str, slots: &[&[&str]], bound: &mut [bool]) -> Option<CmdletTakes> {
    // Parameters that take a value but are not given by position.
    const NAMED: [&str; 9] = [
        "messagedata",
        "maxtriggercount",
        "namespace",
        "computername",
        "credential",
        "timeout",
        "operationtimeoutsec",
        "cimsession",
        "querydialect",
    ];
    let slot = slots
        .iter()
        .position(|names| names.iter().any(|full| full.starts_with(name)));
    match slot {
        _ if name.is_empty() => None,
        Some(slot) if slot + 1 == slots.len() => Some(CmdletTakes::Action),
        Some(slot) => {
            bound[slot] = true;
            Some(CmdletTakes::Other)
        }
        None if NAMED.iter().any(|full| full.starts_with(name)) => Some(CmdletTakes::Other),
        None => None,
    }
}
