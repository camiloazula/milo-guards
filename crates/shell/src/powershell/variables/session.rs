//! Reading the session state a line reaches.
//!
//! This covers the members it calls and the names it chains.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::{normal, SESSION_MEMBERS};
use crate::powershell::blocks;
use crate::powershell::node_kinds;
use crate::unit;

/// Returns what an assigned value says of the session.
///
/// It tells whether the value may reach the session for certain. It does when
/// it names `$ExecutionContext`, a member that leads to the session, or
/// `Get-Variable`. It also gives the other variables it names, which may
/// hold what does. An assignment nested in it (`$a = $b = …`) is read on its
/// own, and gives the variable it sets. The walk does not go into one, so a
/// line is read once whatever its assignments.
pub(super) fn session_parts(value: Node<'_>, source: &str) -> (bool, Vec<String>) {
    let mut direct = false;
    let mut names = Vec::new();
    unit::for_each_node_until(value, |node| match node.kind() {
        node_kinds::ASSIGNMENT_EXPRESSION => {
            let mut cursor = node.walk();
            let left = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == node_kinds::LEFT_ASSIGNMENT_EXPRESSION);
            if let Some(left) = left {
                unit::for_each_node(left, |inner| {
                    if inner.kind() == node_kinds::VARIABLE {
                        names.push(normal(unit::text(&inner, source)));
                    }
                });
            }
            false
        }
        node_kinds::VARIABLE => {
            let text = unit::text(&node, source);
            let name = normal(text);
            if name == "executioncontext" {
                direct = true;
            } else if !text.contains(':') {
                names.push(name);
            }
            false
        }
        node_kinds::MEMBER_NAME => {
            direct |= blocks::called(node, source)
                .is_some_and(|name| SESSION_MEMBERS.contains(&name.as_str()));
            true
        }
        node_kinds::COMMAND => {
            direct |= reads_session(node, source);
            true
        }
        _ => true,
    });
    (direct, names)
}

/// Returns the variables that may reach the session.
///
/// These are `seeds`, and each the line sets from one of them. The `from` map
/// gives, for a variable, the ones set from it.
pub(super) fn closure(seeds: Vec<String>, from: &HashMap<String, Vec<String>>) -> HashSet<String> {
    let mut session: HashSet<String> = HashSet::new();
    let mut queue = seeds;
    while let Some(name) = queue.pop() {
        if !session.insert(name.clone()) {
            continue;
        }
        if let Some(next) = from.get(&name) {
            queue.extend(next.iter().filter(|next| !session.contains(*next)).cloned());
        }
    }
    session
}

/// Whether a command is `Get-Variable`, which may give `$ExecutionContext` by
/// name.
///
/// Examples are `Get-Variable ExecutionContext -ValueOnly` and `gv Exec*`. The
/// variable is the session's.
pub(super) fn reads_session(command: Node<'_>, source: &str) -> bool {
    matches!(
        command_name(command, source).as_deref(),
        Some("get-variable" | "gv")
    )
}

/// Whether a command is `ForEach-Object` given no script block.
///
/// Then it calls a member of each item by its name (`$h | % Add e $b`), or runs
/// a dynamic block.
pub(super) fn calls_members(command: Node<'_>, source: &str) -> bool {
    if command_name(command, source)
        .as_deref()
        .map(super::super::canonical)
        != Some("foreach-object")
    {
        return false;
    }
    let Some(elements) = command.child_by_field_name("command_elements") else {
        return true;
    };
    let mut cursor = elements.walk();
    let block = elements
        .named_children(&mut cursor)
        .any(|element| blocks::written(element));
    !block
}

/// Returns the name a command is run by, as PowerShell finds it.
///
/// The name is in lower case and without its quotes and escapes (`&
/// 'Set-Variable'`). It is without the module it is taken from
/// (`Microsoft.PowerShell.Utility\Set-Variable`). The answer is `None` for a
/// dynamic name (`& $c`, `& ('Set-' + 'Variable')`) and for a block (`& { …
/// }`).
pub(super) fn command_name(command: Node<'_>, source: &str) -> Option<String> {
    let name = command.child_by_field_name("command_name")?;
    let text = unit::text(&name, source)
        .to_ascii_lowercase()
        .replace(['`', '\'', '"'], "");
    if text.contains(['$', '(', '{', '@']) {
        return None;
    }
    Some(
        text.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_string(),
    )
}

/// Returns the name of the member a member access or call ends in.
pub(super) fn member_name(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let name = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == node_kinds::MEMBER_NAME)
        .last();
    name
}

/// Returns what an expression holds inside the brackets around it (`($h)`).
pub(super) fn unwrap_parens(node: Node<'_>) -> Node<'_> {
    let mut node = blocks::unwrap(node);
    for _ in 0..unit::MAX_TREE_DEPTH {
        if node.kind() != node_kinds::PARENTHESIZED_EXPRESSION {
            break;
        }
        match node.named_child(0) {
            Some(inner) => node = blocks::unwrap(inner),
            None => break,
        }
    }
    node
}
