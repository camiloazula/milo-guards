//! The default parameter values a PowerShell line sets in
//! `$PSDefaultParameterValues`.
//!
//! A key's `Cmdlet:Parameter` matches some cmdlet names. PowerShell gives
//! each such cmdlet that parameter with the value, when the command does not
//! name it. So `$PSDefaultParameterValues['Remove-Item:Path'] = '~'` and
//! then `Remove-Item -Recurse` deletes the home directory. A block written
//! out as a value is read where its command runs (see `blocks.rs`). Here a
//! value of any kind is given to the cmdlets as an argument. So their rules
//! judge it as if the line wrote it.
//!
//! The defaults belong to the session. Text `Invoke-Expression` runs takes
//! the ones the line set before it, and may add more. The text a new process
//! runs (`powershell -c '…'`) starts with none (see
//! [`crate::unit::Split::powershell_defaults`]). A block written out, a
//! job's among them, is read where it stands, with the line's.

use std::collections::{HashMap, HashSet};

use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;
use tree_sitter::Node;

use super::session::{session_drive, Session};
use super::{blocks, canonical, is_cmdlet, variables, Param, Params, PowerShellWalker};
use crate::path::WILDCARD_MATCHES_DOT;
use crate::powershell::node_kinds;
use crate::unit::{self, Arg};
use crate::Rule;

/// The variable, as [`variables::root_is`] names it.
const VARIABLE: &str = "psdefaultparametervalues";

/// How many entries are read before the guard stops following defaults.
///
/// Past them, the line is taken to set defaults the guard cannot follow.
///
/// Each cmdlet is given every entry its key matches. So this keeps the work a
/// line can make bounded.
const MOST: usize = 16;

/// How many arguments default values may give the cmdlets of a whole line.
///
/// The texts the line runs in the same session count too. A line pays for
/// each command in length, but not for what a default gives it. Past this,
/// the line is unknown and nothing more is given.
const MOST_GIVEN: usize = 1024;

/// The parameters of `Get-Variable`, `Set-Variable` and `New-Variable`.
const VARIABLE_CMDLET: [Param; 13] = [
    Param::value("name", &[]),
    Param::value("value", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("description", &[]),
    Param::value("option", &[]),
    Param::value("scope", &[]),
    Param::value("visibility", &[]),
    Param::switch("valueonly", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// One entry the line sets.
#[derive(Debug, Clone)]
struct DefaultsEntry {
    /// The cmdlet part of its key, a wildcard pattern in lower case.
    ///
    /// It is `None` when the key is dynamic, which may name any cmdlet.
    cmdlet: Option<String>,
    /// The parameter part, in lower case.
    ///
    /// It is `None` when the key is dynamic or the part holds a wildcard.
    parameter: Option<String>,
    /// The value, as an argument.
    ///
    /// It is text the line writes out, or dynamic: a variable, an expression,
    /// or a block, whose result is the value.
    value: Arg,
    /// Whether the value is a script block written out.
    ///
    /// The cmdlet takes it as one. It is read where the value is set.
    block: bool,
}

/// The nodes of a tree that matter to the table, by kind.
struct TableNodes<'t> {
    assignments: Vec<Node<'t>>,
    calls: Vec<Node<'t>>,
    uses: Vec<Node<'t>>,
    commands: Vec<Node<'t>>,
}

impl<'t> TableNodes<'t> {
    fn of(root: Node<'t>) -> Self {
        let mut found = Self {
            assignments: Vec::new(),
            calls: Vec::new(),
            uses: Vec::new(),
            commands: Vec::new(),
        };
        unit::for_each_node(root, |node| match node.kind() {
            node_kinds::ASSIGNMENT_EXPRESSION => found.assignments.push(node),
            node_kinds::VARIABLE => found.uses.push(node),
            node_kinds::COMMAND => found.commands.push(node),
            node_kinds::INVOKATION_EXPRESSION => found.calls.push(node),
            _ => {}
        });
        found
    }
}

/// The nodes that start at the table, and the uses of its variable.
///
/// The uses are those of the variable read as an entry or the table set.
struct DefaultsTable<'t> {
    starts: HashMap<usize, Node<'t>>,
    read: HashSet<usize>,
}

impl DefaultsTable<'_> {
    /// Whether `node` starts at the table, and if it does, note the use as
    /// read.
    fn reaches(&mut self, node: Node<'_>) -> bool {
        let found = self.starts.get(&node.id()).copied();
        if let Some(variable) = found {
            self.read.insert(variable.id());
        }
        found.is_some()
    }
}

/// One key and value a line sets, before it is a [`DefaultsEntry`].
struct Pair<'t> {
    /// The key, when the line writes it where it can be read.
    key: Option<Node<'t>>,
    value: Node<'t>,
    /// Whether the value is set as it is.
    ///
    /// The other way is `+=`, which makes it of what was there and this.
    plain: bool,
}

/// What the line sets: the pairs, and whether it sets more it cannot read.
#[derive(Default)]
struct Sets<'t> {
    pairs: Vec<Pair<'t>>,
    unread: bool,
}

/// The default parameter values a line sets, read once before its commands
/// are judged.
///
/// They hold wherever on the line they are set. A command before the
/// assignment may run after it, in a loop, a function or a trap.
#[derive(Debug, Default)]
pub(crate) struct Defaults {
    entries: Vec<DefaultsEntry>,
    /// Whether the line may set defaults the guard does not read.
    ///
    /// It may through:
    ///
    /// - the whole table set to a dynamic value;
    /// - a dynamic method;
    /// - the variable reached in any other way
    ///   (`$d = $PSDefaultParameterValues`);
    /// - a variable or item cmdlet that may get, set or make it by its name
    ///   (`Set-Variable PSDefaultParameterValues …`, `Get-Variable
    ///   PSDefaultP*`, `Get-Item Variable:PSDefaultP*`, a dynamic name);
    /// - a method given its name as text;
    /// - more entries than are read.
    ///
    /// Every cmdlet's paths are then dynamic.
    unread: bool,
}

/// Whether `pattern`, a variable's name as a cmdlet gets it, may name the
/// table.
///
/// The name may be in any case, with a scope, or a wildcard pattern.
fn names_table(pattern: &str) -> bool {
    let lower = pattern.trim_matches(['\'', '"']).to_ascii_lowercase();
    let name = ["global:", "script:", "local:", "private:"]
        .iter()
        .find_map(|scope| lower.strip_prefix(scope))
        .unwrap_or(&lower);
    if name.contains(['*', '?', '[']) {
        glob::matches(name, VARIABLE, Flavour::Windows, WILDCARD_MATCHES_DOT)
    } else {
        name == VARIABLE
    }
}

/// Whether `key` gets, sets or makes a variable by its name.
///
/// These are `Get-Variable`, `Set-Variable` and `New-Variable`, by name or
/// alias.
fn by_name(key: &str) -> bool {
    matches!(
        key,
        "get-variable" | "gv" | "set-variable" | "set" | "sv" | "new-variable" | "nv"
    )
}

/// Whether `text` holds `word`, in any case.
fn holds(text: &str, word: &str) -> bool {
    text.as_bytes()
        .windows(word.len())
        .any(|window| window.eq_ignore_ascii_case(word.as_bytes()))
}

/// Whether the command `node` is a line's own statement, alone in its pipeline.
///
/// What it gets is printed, and nothing can call a method on it.
fn printed(node: Node<'_>) -> bool {
    let mut node = node;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            node_kinds::PIPELINE | node_kinds::PIPELINE_CHAIN
                if parent.named_child_count() == 1 =>
            {
                node = parent;
            }
            node_kinds::STATEMENT_LIST => {
                return parent.parent().is_some_and(|top| top.parent().is_none())
            }
            _ => return false,
        }
    }
    false
}

/// Whether `kind` is a node kind of a chain of members, items and calls.
///
/// They go down to the variable it starts at, as [`variables::root_is`] walks
/// it.
fn chain(kind: &str) -> bool {
    matches!(
        kind,
        node_kinds::LEFT_ASSIGNMENT_EXPRESSION
            | node_kinds::MEMBER_ACCESS
            | node_kinds::ELEMENT_ACCESS
            | node_kinds::INVOKATION_EXPRESSION
            | node_kinds::PARENTHESIZED_EXPRESSION
    ) || blocks::WRAPPERS.contains(&kind)
}

/// Holds what a command's words and place say of its reach to the defaults.
#[derive(Clone, Copy)]
struct CommandReach {
    /// A word of the command may name a variable.
    words_name_variable: bool,
    /// What the command gets is only printed (see [`printed`]).
    only_printed: bool,
}

impl PowerShellWalker<'_> {
    /// Reads the defaults the tree under `root` sets, and adds them to the
    /// session's.
    ///
    /// See [`Defaults`].
    pub(super) fn read_defaults(&mut self, root: Node<'_>) {
        let found = TableNodes::of(root);
        let mut table = DefaultsTable {
            starts: self.chain_starts(root, &found.uses),
            read: HashSet::new(),
        };
        let mut sets = Sets::default();
        for node in found.assignments {
            self.assignment_sets(node, &mut table, &mut sets);
        }
        for node in found.calls {
            self.call_sets(node, &mut table, &mut sets);
        }
        // The variable reached any other way may be the table, set under
        // another name.
        if found.uses.into_iter().any(|node| {
            !table.read.contains(&node.id()) && variables::root_is(node, self.source, VARIABLE)
        }) {
            sets.unread = true;
        }
        for command in found.commands {
            sets.unread |= self.reaches_table(command);
        }
        let mut unread = sets.unread;
        let entries = self.entries(sets.pairs, &mut unread);
        let defaults = self.split.powershell_defaults_mut();
        defaults.entries.extend(entries);
        defaults.unread |= unread;
        // A cmdlet may then take a parameter the line does not write for it
        // (`'Stop-EC2Instance:Terminate'`).
        self.split.note_sets_defaults(unread);
    }

    /// Returns the variable each chain of member accesses and calls starts at.
    ///
    /// Only chains that start at the table are kept. The map is worked out
    /// from the variable up, once for each node. So a long chain is not
    /// walked down again from each of its calls. A line that never uses the
    /// variable has no chain to walk.
    fn chain_starts<'t>(&self, root: Node<'t>, uses: &[Node<'t>]) -> HashMap<usize, Node<'t>> {
        let mut starts: HashMap<usize, Node<'_>> = uses
            .iter()
            .filter(|node| variables::root_is(**node, self.source, VARIABLE))
            .map(|node| (node.id(), *node))
            .collect();
        let mut chains = Vec::new();
        if !starts.is_empty() {
            unit::for_each_node(root, |node| {
                if chain(node.kind()) {
                    chains.push(node);
                }
            });
        }
        for node in chains.iter().rev() {
            let first = node.named_child(0);
            let wrapper = blocks::WRAPPERS.contains(&node.kind());
            if wrapper && node.named_child_count() != 1 {
                continue;
            }
            if let Some(start) = first.and_then(|first| starts.get(&first.id()).copied()) {
                starts.insert(node.id(), start);
            }
        }
        starts
    }

    /// Notes what an assignment to the table, or to an entry of it, sets.
    fn assignment_sets<'t>(
        &self,
        node: Node<'t>,
        table: &mut DefaultsTable<'t>,
        sets: &mut Sets<'t>,
    ) {
        let Some(left) = node.named_child(0) else {
            return;
        };
        if !table.reaches(left) {
            return;
        }
        let Some(value) = node.child_by_field_name("value") else {
            sets.unread = true;
            return;
        };
        // `+=` and the like make a value of what was there and this.
        let plain = self
            .source
            .get(left.end_byte()..value.start_byte())
            .is_some_and(|between| between.trim() == "=");
        // `$PSDefaultParameterValues['Remove-Item:Path'] = '~'`
        if let Some(key) = blocks::assigned_key(left) {
            sets.pairs.push(Pair {
                key: Some(key),
                value,
                plain,
            });
            return;
        }
        // `$PSDefaultParameterValues = @{ 'Remove-Item:Path' = '~' }`
        let literal = blocks::unwrap(value);
        if literal.kind() != node_kinds::HASH_LITERAL_EXPRESSION {
            sets.unread = true;
            return;
        }
        let Some(body) = literal.named_child(0) else {
            return;
        };
        let mut cursor = body.walk();
        for entry in body.named_children(&mut cursor) {
            let mut cursor = entry.walk();
            let parts: Vec<Node<'_>> = entry.named_children(&mut cursor).collect();
            let key = parts.first().and_then(|key| key.named_child(0));
            let value = parts
                .last()
                .filter(|value| value.kind() != node_kinds::KEY_EXPRESSION);
            match (entry.kind(), value) {
                (node_kinds::HASH_ENTRY, Some(value)) => sets.pairs.push(Pair {
                    key,
                    value: *value,
                    plain: true,
                }),
                _ => sets.unread = true,
            }
        }
    }

    /// Notes what a call on the table sets.
    fn call_sets<'t>(&self, node: Node<'t>, table: &mut DefaultsTable<'t>, sets: &mut Sets<'t>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let Some(object) = children.first() else {
            return;
        };
        if !table.reaches(*object) {
            // A method given the variable's name as text may get or set
            // it (`$ExecutionContext.SessionState.PSVariable.Set(…)`).
            sets.unread |= self.names_table_in(&children);
            return;
        }
        let method = children
            .iter()
            .find(|child| child.kind() == node_kinds::MEMBER_NAME)
            .and_then(|member| blocks::called(*member, self.source));
        match method.as_deref() {
            // A dynamic method may add one.
            None => sets.unread = true,
            // `.Add(key, value)`, `.set_Item(key, value)`
            Some("add" | "set_item") => {
                let values = children
                    .iter()
                    .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
                    .and_then(|list| list.named_child(0));
                let Some(values) = values else {
                    return;
                };
                let mut cursor = values.walk();
                let mut values = values.named_children(&mut cursor);
                match (values.next(), values.next()) {
                    (Some(key), Some(value)) => sets.pairs.push(Pair {
                        key: Some(key),
                        value,
                        plain: true,
                    }),
                    _ => sets.unread = true,
                }
            }
            // `.Remove(key)`, `.Clear()` and the reads set none.
            Some(_) => {}
        }
    }

    /// Returns the entries the pairs make, as many as are read.
    ///
    /// The flag `unread` is set when there are more.
    fn entries(&mut self, pairs: Vec<Pair<'_>>, unread: &mut bool) -> Vec<DefaultsEntry> {
        let mut entries = Vec::new();
        let had = self.split.powershell_defaults().entries.len();
        for pair in pairs {
            if had + entries.len() >= MOST {
                *unread = true;
                break;
            }
            entries.extend(self.entry(pair));
        }
        entries
    }

    /// Returns the entry a pair makes.
    ///
    /// A key without a parameter (`Disabled`) gives none.
    fn entry(&mut self, pair: Pair<'_>) -> Option<DefaultsEntry> {
        let Pair { key, value, plain } = pair;
        let block = plain && blocks::written(value);
        let value = if plain {
            self.default_value(value)
        } else {
            Arg::Unknown(unit::text(&value, self.source).to_string())
        };
        let key = key.and_then(|key| blocks::plain_text(blocks::unwrap(key), self.source));
        let (cmdlet, parameter) = match key {
            Some(key) => {
                let (cmdlet, parameter) = key.split_once(':')?;
                let parameter = parameter.trim();
                let plain = !parameter.is_empty() && !parameter.contains(['*', '?', '[', ']']);
                (
                    Some(cmdlet.trim().to_string()),
                    plain.then(|| parameter.to_string()),
                )
            }
            None => (None, None),
        };
        Some(DefaultsEntry {
            cmdlet,
            parameter,
            value,
            block,
        })
    }

    /// Whether any argument of a method call is text that names the table.
    fn names_table_in(&self, children: &[Node<'_>]) -> bool {
        let Some(list) = children
            .iter()
            .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
            .and_then(|list| list.named_child(0))
        else {
            return false;
        };
        let mut found = false;
        let mut cursor = list.walk();
        for value in list.named_children(&mut cursor) {
            let value = blocks::unwrap(value);
            found |= blocks::plain_text(value, self.source).is_some_and(|text| names_table(&text));
        }
        found
    }

    /// Whether the command `node` may get, set or make the table by its name.
    ///
    /// It may when it is one of these:
    ///
    /// - `Get-Variable`, `Set-Variable` or `New-Variable` given the table's
    ///   name, a wildcard that matches it, or a dynamic name. The cmdlet may be
    ///   named by name or alias, or by a name the line makes stand for one.
    /// - `Get-Variable` given no name, which gets every variable.
    /// - Any cmdlet given a path on the `Variable:` drive that may name it,
    ///   the drive itself among them.
    ///
    /// What a cmdlet that gets only prints, alone as a statement of the
    /// line, sets nothing.
    fn reaches_table(&mut self, node: Node<'_>) -> bool {
        // A program that is no cmdlet reaches no variable of the session.
        let keys: Vec<String> = self
            .session_keys(node)
            .iter()
            .map(|key| canonical(key).to_string())
            .filter(|key| by_name(key) || is_cmdlet(key))
            .collect();
        if keys.is_empty() {
            return false;
        }
        let reach = CommandReach {
            words_name_variable: self.words_may_name_variable(node),
            only_printed: printed(node),
        };
        keys.iter()
            .any(|key| self.key_reaches_table(node, key, reach))
    }

    /// Whether the command `node`, run as the cmdlet `key`, may reach the
    /// defaults.
    ///
    /// The defaults are a table (see [`Self::reaches_table`]).
    ///
    /// The `reach` says whether a word of it may name a variable, and whether
    /// what it gets is only printed.
    fn key_reaches_table(&self, node: Node<'_>, key: &str, reach: CommandReach) -> bool {
        let CommandReach {
            words_name_variable: words,
            only_printed: printed,
        } = reach;
        let by_name = by_name(key);
        let gets = key.starts_with("get-") || key == "gv";
        // A location cmdlet goes to the drive, which reaches nothing
        // itself: a plain name after it may (below).
        let location = super::names_location(key);
        if (gets && printed) || location || !(by_name || words || self.variable_location) {
            return false;
        }
        let args = self.plain_args(node, Some(key));
        let names = |arg: &Arg| arg.known().is_none_or(names_table);
        let mut reaches = by_name && {
            let params = Params::cmdlet(&args, &VARIABLE_CMDLET);
            let mut given = params.values(&["name"]);
            if gets {
                given.extend(params.values(&["include"]));
                given.extend(params.positional.iter().copied());
            } else if given.is_empty() {
                given.extend(params.positional.first().copied());
            }
            (gets && given.is_empty()) || given.into_iter().any(names)
        };
        // `Get-Item Variable:PSDefaultP*`, `New-Item -Path Variable: -Name …`,
        // and a dynamic path that starts on the drive.
        reaches |= args.iter().any(|arg| {
            if let Some(text) = arg.known() {
                return session_drive(text).is_some_and(|(drive, name)| {
                    drive == Session::Variables && (name.is_empty() || names_table(&name))
                });
            }
            let text = arg.text().trim_start_matches(['"', '\'']);
            text.get(..9)
                .is_some_and(|head| head.eq_ignore_ascii_case("variable:"))
        });
        // `cd Variable:; Set-Item PSDefaultParameterValues …`.
        reaches |= self.variable_location
            && args.iter().any(|arg| {
                arg.known()
                    .is_some_and(|text| !text.starts_with('-') && names_table(text))
            });
        // `-OutVariable PSDefaultParameterValues`.
        reaches |= super::variables_set(key, &args)
            .iter()
            .any(|name| names_table(name));
        reaches
    }

    /// Whether a word of the command `node` may name a variable.
    ///
    /// Only such a command has its arguments read. Such a word is one on
    /// the `Variable:` drive, or `-OutVariable` and `-PipelineVariable` by
    /// any of their names (backticks taken off, as PowerShell does). A
    /// block among them holds commands of its own.
    fn words_may_name_variable(&self, node: Node<'_>) -> bool {
        node.child_by_field_name("command_elements")
            .is_some_and(|elements| {
                let mut cursor = elements.walk();
                let found = elements.named_children(&mut cursor).any(|element| {
                    let word = matches!(
                        element.kind(),
                        node_kinds::GENERIC_TOKEN | node_kinds::COMMAND_PARAMETER
                    );
                    if !word
                        && (element.kind() == node_kinds::COMMAND_ARGUMENT_SEP
                            || blocks::written(element))
                    {
                        return false;
                    }
                    let text = unit::text(&element, self.source);
                    let bare;
                    let text = if text.contains('`') {
                        bare = text.replace('`', "");
                        bare.as_str()
                    } else {
                        text
                    };
                    ["variable", "-ov", "-outv", "-pv", "-pi"]
                        .iter()
                        .any(|word| holds(text, word))
                });
                found
            })
    }

    /// Returns a value as an argument: text written out, or dynamic.
    fn default_value(&self, node: Node<'_>) -> Arg {
        match self.environment_value(node) {
            Arg::Null => Arg::Unknown(unit::text(&node, self.source).to_string()),
            value => value,
        }
    }

    /// Returns a value given to a variable: text written out, `$null`, or dynamic.
    pub(super) fn environment_value(&self, node: Node<'_>) -> Arg {
        let mut value = node;
        while value.kind() != node_kinds::STRING_LITERAL && value.named_child_count() == 1 {
            match value.named_child(0) {
                Some(only) => value = only,
                None => break,
            }
        }
        match self.expr(value) {
            known @ Arg::Known(_) if value.kind() == node_kinds::STRING_LITERAL => known,
            Arg::Null => Arg::Null,
            _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
        }
    }

    /// Gives the cmdlet `key` the defaults the session sets for it.
    ///
    /// They go after its own `args`. A default for a named parameter is given
    /// by name (`-Path:` and the value), unless the command names that
    /// parameter itself. A value whose parameter is dynamic is given as an
    /// argument by position. A session that may set defaults the guard does not
    /// read gives it a dynamic argument. A program that is no cmdlet takes no
    /// defaults. Past [`MOST_GIVEN`] arguments on the line, the line is unknown
    /// and none is given.
    pub(super) fn give_defaults(
        &mut self,
        key: &str,
        args: &mut Vec<Arg>,
        shapes: &mut Vec<blocks::Shape>,
    ) {
        let defaults = self.split.powershell_defaults();
        if (defaults.entries.is_empty() && !defaults.unread)
            || self.split.defaults_given() > MOST_GIVEN
        {
            return;
        }
        let name = canonical(key);
        if !is_cmdlet(name) {
            return;
        }
        let mut given = defaults_for(defaults, name, args);
        if defaults.unread {
            given.push((
                blocks::Shape::default(),
                Arg::Unknown(format!("${VARIABLE}")),
            ));
        }
        if !self.split.count_defaults_given(given.len(), MOST_GIVEN) {
            self.split.problem(
                Rule::Unknown,
                "gives default parameter values to more commands than the guard reads",
                None,
            );
            return;
        }
        for (shape, arg) in given {
            args.push(arg);
            shapes.push(shape);
        }
    }
}

/// Returns the defaults that `defaults` gives the cmdlet `name`, after its own `args`.
///
/// Each comes with the shape of its word (see [`PowerShellWalker::give_defaults`]).
fn defaults_for(defaults: &Defaults, name: &str, args: &[Arg]) -> Vec<(blocks::Shape, Arg)> {
    let named = |parameter: &str| {
        args.iter().any(|arg| {
            arg.known().is_some_and(|word| {
                word.strip_prefix('-')
                    .is_some_and(|word| word.trim_end_matches(':').eq_ignore_ascii_case(parameter))
            })
        })
    };
    let shape = |block: bool, value: &Arg| blocks::Shape {
        block,
        plain: block || value.known().is_some(),
        ..blocks::Shape::default()
    };
    let mut given = Vec::new();
    for entry in &defaults.entries {
        let matches = entry.cmdlet.as_deref().is_none_or(|cmdlet| {
            glob::matches(cmdlet, name, Flavour::Windows, WILDCARD_MATCHES_DOT)
        });
        if !matches {
            continue;
        }
        match entry.parameter.as_deref() {
            Some(parameter) if named(parameter) => {}
            Some(parameter) => {
                let flag = Arg::Known(format!("-{parameter}:"));
                // The flag is a plain word, not a block.
                let flag_shape = blocks::Shape {
                    plain: true,
                    ..blocks::Shape::default()
                };
                given.push((flag_shape, flag));
                given.push((shape(entry.block, &entry.value), entry.value.clone()));
            }
            None => given.push((shape(entry.block, &entry.value), entry.value.clone())),
        }
    }
    given
}
