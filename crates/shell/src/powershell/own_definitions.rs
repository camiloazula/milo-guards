//! The aliases and functions a line defines for itself.
//!
//! This also covers the variables an assignment sets that they depend on.

use tree_sitter::Node;

use super::aliases::{AliasSet, Setting, Stands};
use super::blocks;
use super::params::{by_position, SET_ALIAS, SET_ITEM};
use super::{is_splat, PowerShellWalker};
use crate::powershell::node_kinds;
use crate::unit::{self, Arg};
use crate::{Rule, Shell};

/// Returns the left side of an assignment, inside the nodes the grammar wraps it in.
///
/// Parentheses are among those nodes. The left side is a variable, a cast of
/// one, or a list of targets.
fn assigned_list(node: Node<'_>) -> Node<'_> {
    let mut node = node;
    loop {
        node = blocks::unwrap(node);
        if !matches!(
            node.kind(),
            node_kinds::LEFT_ASSIGNMENT_EXPRESSION | node_kinds::PARENTHESIZED_EXPRESSION
        ) || node.named_child_count() != 1
        {
            return node;
        }
        match node.named_child(0) {
            Some(only) => node = only,
            None => return node,
        }
    }
}

/// Returns the variable a target of an assignment sets (`$x`, `[string]$x`, `($x)`).
///
/// It is given when it is one: not an item or a member of one (`$a[0]`,
/// `$a.b`).
fn assigned_variable(node: Node<'_>) -> Option<Node<'_>> {
    let mut node = node;
    loop {
        node = blocks::unwrap(node);
        node = match node.kind() {
            node_kinds::VARIABLE => return Some(node),
            node_kinds::CAST_EXPRESSION => {
                let last = node.named_child_count().checked_sub(1)?;
                node.named_child(u32::try_from(last).ok()?)?
            }
            node_kinds::EXPRESSION_WITH_UNARY_OPERATOR | node_kinds::PARENTHESIZED_EXPRESSION
                if node.named_child_count() == 1 =>
            {
                node.named_child(0)?
            }
            _ => return None,
        };
    }
}

/// Returns the variables on the left side of an assignment.
///
/// Any assignment inside it is read on its own. The walk has no recursion,
/// so a deep tree cannot overflow the stack.
fn left_variables(left: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    let mut cursor = left.walk();
    loop {
        let node = cursor.node();
        if node.kind() == node_kinds::VARIABLE {
            found.push(node);
        }
        if node.kind() != node_kinds::ASSIGNMENT_EXPRESSION && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// Returns a variable's name in lower case, without `$` or braces, with its scope.
///
/// The scope may be a drive: `${function:x}` is `function:x`. The function
/// [`variable_name`] drops the scope and the drive.
fn scoped_variable_name(node: Node<'_>, source: &str) -> Option<String> {
    let name = unit::text(&node, source).trim().to_ascii_lowercase();
    name.strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| name.strip_prefix('$'))
        .map(str::to_string)
}

/// Returns the alias a path of the `Alias:` drive names (`Alias:x`, `alias:\x`).
///
/// It is given when the path names one alias. A wildcard is not one, as it may
/// match any number of them.
fn alias_item(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once(':')?;
    if !drive.eq_ignore_ascii_case("alias") {
        return None;
    }
    let name = rest.strip_prefix(['\\', '/']).unwrap_or(rest);
    (!name.is_empty() && !name.contains(['*', '?', '[', '\\', '/'])).then(|| name.to_string())
}

/// Returns a name without the scope in front of it (`global:f` is `f`).
fn unscoped(name: &str) -> &str {
    ["global:", "script:", "local:", "private:"]
        .iter()
        .find_map(|scope| name.strip_prefix(scope))
        .unwrap_or(name)
}

impl PowerShellWalker<'_> {
    /// Reads the aliases and functions the line sets, before its commands are
    /// judged.
    ///
    /// See [`Aliases`].
    ///
    /// They are set by `Set-Alias`, `New-Alias`, `Set-Item Alias:NAME`,
    /// `$alias:NAME = …`, and `$function:NAME = …` with a body that is not a
    /// block written out. A dynamic name makes the line unknown. So does a name
    /// the line may already have run as a command, when a script this line runs
    /// sets it.
    pub(super) fn define(&mut self, root: Node<'_>) {
        let mut found = Vec::new();
        unit::for_each_node(root, |node| match node.kind() {
            node_kinds::COMMAND => found.extend(self.alias_command(node)),
            node_kinds::ASSIGNMENT_EXPRESSION => found.extend(self.assigned_name(node)),
            _ => {}
        });
        for Setting { name, stands, text } in found {
            let Some(name) = name else {
                self.split.problem(
                    Rule::Unknown,
                    "sets an alias whose name is only known when it runs",
                    Some(&text),
                );
                continue;
            };
            match self.split.powershell_aliases_mut().set(&name, stands) {
                AliasSet::Noted => {
                    // Only a script the line runs can set a name after a
                    // command of that name was judged. That command may run
                    // after it: in a function body, a loop or a trap.
                    let judged = self.split.units().iter().any(|unit| {
                        unit.shell == Shell::PowerShell
                            && unit
                                .program
                                .known()
                                .is_some_and(|program| program.eq_ignore_ascii_case(&name))
                    });
                    if judged {
                        self.split.problem(
                            Rule::Unknown,
                            "sets an alias or function for a command the line may have run already",
                            Some(&text),
                        );
                    }
                }
                AliasSet::Over { first: true } => self.split.problem(
                    Rule::Unknown,
                    "sets more aliases and functions than the guard reads",
                    Some(&text),
                ),
                AliasSet::Again | AliasSet::Over { first: false } => {}
            }
        }
    }

    /// Returns the aliases a command sets.
    ///
    /// - `Set-Alias` and `New-Alias` (`sal`, `nal`).
    /// - `Set-Item` (`si`) on paths of the `Alias:` drive.
    /// - `Import-Alias` (`ipal`), whose names are in a file.
    ///
    /// A name is `None` when it is dynamic: given by a variable or a splat, or
    /// not given at all. Both cmdlets also take their name from the properties
    /// of what the pipeline hands them. The text is the command's.
    fn alias_command(&self, node: Node<'_>) -> Vec<Setting> {
        let Some(key) = self.command_key(node) else {
            return Vec::new();
        };
        if !matches!(
            key.as_str(),
            "set-alias" | "new-alias" | "set-item" | "import-alias"
        ) {
            return Vec::new();
        }
        let text = unit::text(&node, self.source).to_string();
        // `Import-Alias` sets every alias in a file, which the line may have
        // written itself. Their names are dynamic.
        if key == "import-alias" {
            return vec![Setting::new(None, Stands::Unknown, text)];
        }
        let bound = self.bound_args(node);
        let splat = self.has_splat(node);
        let target = |value: Option<&Arg>| match value {
            Some(Arg::Known(command)) => Stands::Command(command.clone()),
            _ => Stands::Unknown,
        };
        let unknown = || vec![Setting::new(None, Stands::Unknown, text.clone())];
        if key == "set-item" {
            let params = bound.params(&SET_ITEM);
            let (path, value) = by_position(&params, &["path", "literalpath"], &["value"]);
            // No path: it may come from what the pipeline hands it.
            let Some(path) = path else {
                return unknown();
            };
            let stands = target(value);
            // A list of paths sets each one.
            return bound
                .items(path)
                .iter()
                .filter_map(|path| alias_item(path.known()?))
                .map(|name| Setting::new(Some(name), stands.clone(), text.clone()))
                .collect();
        }
        let params = bound.params(&SET_ALIAS);
        let (name, value) = by_position(&params, &["name"], &["value"]);
        // A splat may hold the name, or the value, or both.
        if splat && !(params.has(&["name"]) && params.has(&["value"])) {
            return unknown();
        }
        match name {
            Some(name) => vec![Setting::new(
                name.known().map(str::to_string),
                target(value),
                text,
            )],
            None => unknown(),
        }
    }

    /// Whether the command `node` is given a splat (`@p`).
    fn has_splat(&self, node: Node<'_>) -> bool {
        node.child_by_field_name("command_elements")
            .is_some_and(|elements| {
                let mut cursor = elements.walk();
                let any = elements
                    .named_children(&mut cursor)
                    .any(|element| is_splat(element, self.source));
                any
            })
    }

    /// Returns the names an assignment sets.
    ///
    /// `$alias:x = 'Remove-Item'` sets an alias. `$function:f = $b` sets a
    /// function whose body is dynamic. A block written out is read where it
    /// stands, as the body it is. With several targets (`$alias:x, $y =
    /// 'Remove-Item', 1`) each takes the value in its place. The last one takes
    /// what is left. So a target whose value cannot be paired that way is
    /// dynamic. A target may be in parentheses (`($alias:x) = …`). The guard
    /// may not read some other variable of the `Alias:` or `Function:` drive on
    /// the left side as a target. Such a variable is taken to set its name to a
    /// dynamic value.
    fn assigned_name(&self, node: Node<'_>) -> Vec<Setting> {
        let (Some(whole), Some(value)) = (node.named_child(0), node.child_by_field_name("value"))
        else {
            return Vec::new();
        };
        let text = unit::text(&node, self.source);
        let targets = assigned_targets(assigned_list(whole));
        // The value each target takes, when it is written out.
        let values = paired_values(blocks::unwrap(value), targets.len());
        let mut found = Vec::new();
        for (at, target) in targets.iter().enumerate() {
            let Some(name) = target.and_then(|target| scoped_variable_name(target, self.source))
            else {
                continue;
            };
            found.extend(self.target_setting(&name, values.get(at).copied(), text));
        }
        // Fail closed on a target the guard does not read as one.
        for variable in left_variables(whole) {
            if targets.contains(&Some(variable)) {
                continue;
            }
            let Some(name) = scoped_variable_name(variable, self.source) else {
                continue;
            };
            if let Some(alias) = name.strip_prefix("alias:") {
                found.push(Setting::new(
                    Some(unscoped(alias).to_string()),
                    Stands::Unknown,
                    text.to_string(),
                ));
            } else if let Some(function) = name.strip_prefix("function:") {
                found.push(Setting::new(
                    Some(unscoped(function).to_string()),
                    Stands::Function,
                    text.to_string(),
                ));
            }
        }
        found
    }

    /// Returns what the target variable `name` of an assignment sets.
    ///
    /// The assignment is written `text`. The `value` is the value it takes,
    /// when that is written out.
    fn target_setting(&self, name: &str, value: Option<Node<'_>>, text: &str) -> Option<Setting> {
        if let Some(alias) = name.strip_prefix("alias:") {
            let stands = match value.map(|value| self.expr(blocks::unwrap(value))) {
                Some(Arg::Known(command)) => Stands::Command(command),
                _ => Stands::Unknown,
            };
            Some(Setting::new(
                Some(unscoped(alias).to_string()),
                stands,
                text.to_string(),
            ))
        } else if let Some(function) = name.strip_prefix("function:") {
            (!value.is_some_and(blocks::written)).then(|| {
                Setting::new(
                    Some(unscoped(function).to_string()),
                    Stands::Function,
                    text.to_string(),
                )
            })
        } else {
            None
        }
    }
}

/// Returns the targets of an assignment whose left side is `left`.
///
/// They are each target of a list, or the one.
fn assigned_targets(left: Node<'_>) -> Vec<Option<Node<'_>>> {
    match left.kind() {
        node_kinds::ARRAY_LITERAL_EXPRESSION if left.named_child_count() > 1 => {
            let mut cursor = left.walk();
            let targets = left
                .named_children(&mut cursor)
                .map(assigned_variable)
                .collect();
            targets
        }
        _ => vec![assigned_variable(left)],
    }
}

/// Returns the value each of `count` targets takes from `value`, when it is written
/// out.
///
/// One target takes the value. More take the elements of a list as long as
/// they are. Otherwise there are none.
fn paired_values(value: Node<'_>, count: usize) -> Vec<Node<'_>> {
    if count == 1 {
        vec![value]
    } else if value.kind() == node_kinds::ARRAY_LITERAL_EXPRESSION {
        let mut cursor = value.walk();
        let values: Vec<Node<'_>> = value.named_children(&mut cursor).collect();
        if values.len() == count {
            values
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    }
}
