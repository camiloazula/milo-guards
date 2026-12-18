//! Reading the event hooks a line sets.
//!
//! A hook is a member assigned a script block, or a method called with one.

use tree_sitter::Node;

use super::{bare, unwrap, written, HOOKS};
use crate::powershell::node_kinds;
use crate::unit::Split;
use crate::{unit, Rule};

/// Returns the method a call names, in lower case, when the name is written out.
///
/// A name is written out when it is a plain name, or a string with no dynamic
/// part. Such a string is a quoted name, or one with a backtick escape in
/// double quotes. The answer is `None` for a variable, an expression, a block,
/// or an expandable string with a `$` part in it.
pub(crate) fn called(member: Node<'_>, source: &str) -> Option<String> {
    let name = member.named_child(0)?;
    match name.kind() {
        node_kinds::SIMPLE_NAME => Some(bare(unit::text(&name, source))),
        _ => plain_text(name, source),
    }
}

/// Returns the text a string literal holds, in lower case, when no part is dynamic.
///
/// The string is single-quoted, or double-quoted with no `$` part.
pub(crate) fn plain_text(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() != node_kinds::STRING_LITERAL {
        return None;
    }
    let text = unit::text(&node, source);
    let quote = text.chars().next()?;
    let inner = text.get(1..text.len().checked_sub(1)?)?;
    let plain = match node.named_child(0) {
        Some(part) if part.kind() == node_kinds::VERBATIM_STRING_CHARACTERS => quote == '\'',
        Some(part) if part.kind() == node_kinds::EXPANDABLE_STRING_LITERAL => {
            quote == '"' && part.named_child_count() == 0
        }
        _ => false,
    };
    plain.then(|| {
        let inner = if quote == '"' {
            super::super::unescape(inner)
        } else {
            inner.to_string()
        };
        inner.to_ascii_lowercase()
    })
}

/// Returns the name of the property or method a member access or call ends in.
///
/// It is as written (`CommandNotFoundAction`, `"CommandNotFoundAction"`), in
/// lower case.
pub(super) fn member(node: Node<'_>, source: &str) -> Option<String> {
    let mut cursor = node.walk();
    let name = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == node_kinds::MEMBER_NAME)
        .last()?;
    Some(bare(unit::text(&name, source)))
}

/// Reads a hook that runs for every command.
///
/// An example is `$ExecutionContext.InvokeCommand.CommandNotFoundAction = $b`.
/// The guard reads the block only when it is written out.
pub(crate) fn hook(split: &mut Split, node: Node<'_>, source: &str) {
    let Some(right) = node.child_by_field_name("value") else {
        return;
    };
    if assigned_member(node, source).is_some_and(|name| HOOKS.contains(&name.as_str()))
        && !written(right)
    {
        split.problem(
            Rule::Unknown,
            "sets a hook that runs a script block only known when it runs",
            Some(unit::text(&node, source)),
        );
    }
}

/// Returns the property an assignment sets, in lower case.
///
/// Examples are `$x.CommandNotFoundAction = …` and
/// `[Environment]::CurrentDirectory = …`. The answer is `None` when it sets a
/// variable.
pub(crate) fn assigned_member(node: Node<'_>, source: &str) -> Option<String> {
    let mut left = node.named_child(0)?;
    // The grammar wraps the target in a chain of one-child nodes.
    while left.kind() != node_kinds::MEMBER_ACCESS && left.named_child_count() == 1 {
        left = left.named_child(0)?;
    }
    if left.kind() != node_kinds::MEMBER_ACCESS {
        return None;
    }
    member(left, source)
}

/// Whether a method call sets a hook (`$ExecutionContext.InvokeCommand
/// .set_PreCommandLookupAction({ … })`), whose block runs later.
pub(crate) fn sets_hook(node: Node<'_>, source: &str) -> bool {
    let mut cursor = node.walk();
    let member = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == node_kinds::MEMBER_NAME);
    member
        .and_then(|member| called(member, source))
        .and_then(|method| {
            method
                .strip_prefix("set_")
                .map(|property| HOOKS.contains(&property))
        })
        .unwrap_or(false)
}

/// Reads the same hook set by its method.
///
/// An example is
/// `$ExecutionContext.InvokeCommand.set_CommandNotFoundAction($b)`. The
/// `method` is the name called, and `children` are the parts of the call.
pub(crate) fn hook_call(
    split: &mut Split,
    method: &str,
    children: &[Node<'_>],
    node: Node<'_>,
    source: &str,
) {
    let Some(property) = method.strip_prefix("set_") else {
        return;
    };
    if !HOOKS.contains(&property) {
        return;
    }
    if !first_argument(children).is_some_and(written) {
        split.problem(
            Rule::Unknown,
            "sets a hook that runs a script block only known when it runs",
            Some(unit::text(&node, source)),
        );
    }
}

/// Returns the first argument a method call is given; `children` are the call's
/// parts.
pub(crate) fn first_argument<'tree>(children: &[Node<'tree>]) -> Option<Node<'tree>> {
    let list = children
        .iter()
        .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)?;
    list.named_child(0)?.named_child(0)
}

/// Returns the string a method call is given first, when written out as one.
///
/// An example is `Create('…')`. The `children` are the call's parts.
pub(crate) fn first_string<'tree>(children: &[Node<'tree>]) -> Option<Node<'tree>> {
    let mut node = first_argument(children)?;
    loop {
        if node.kind() == node_kinds::STRING_LITERAL {
            return Some(node);
        }
        if node.named_child_count() != 1 {
            return None;
        }
        node = node.named_child(0)?;
    }
}

/// What one link of a chain of members, items and calls says of a hook.
pub(crate) enum HookLink<'tree> {
    /// The link names a hook as text itself (see `PowerShellWalker::names_hook`).
    NamesHook,
    /// The link names none, and the chain goes on to the object before it.
    Next(Node<'tree>),
    /// The link names none, and the chain ends.
    End,
}

/// Reads one link of a chain of members, items and calls, `node`, unwrapped.
pub(crate) fn hook_link<'tree>(node: Node<'tree>, source: &str) -> HookLink<'tree> {
    match node.kind() {
        node_kinds::ELEMENT_ACCESS | node_kinds::INVOKATION_EXPRESSION => {
            let mut cursor = node.walk();
            let named = node.named_children(&mut cursor).skip(1).any(|part| {
                let parts = if part.kind() == node_kinds::ARGUMENT_LIST {
                    part.named_child(0).map_or(Vec::new(), |list| {
                        let mut cursor = list.walk();
                        list.named_children(&mut cursor).collect()
                    })
                } else {
                    vec![part]
                };
                parts.into_iter().any(|part| hook_text(part, source))
            });
            if named {
                return HookLink::NamesHook;
            }
        }
        node_kinds::MEMBER_ACCESS | node_kinds::PARENTHESIZED_EXPRESSION => {}
        _ => return HookLink::End,
    }
    node.named_child(0)
        .map_or(HookLink::End, |object| HookLink::Next(unwrap(object)))
}

/// Whether an expression is text that names a hook (`'CommandNotFoundAction'`).
pub(super) fn hook_text(node: Node<'_>, source: &str) -> bool {
    let node = unwrap(node);
    node.kind() == node_kinds::STRING_LITERAL
        && HOOKS.contains(&bare(unit::text(&node, source)).as_str())
}

/// Whether any argument a method call is given is `test`; `children` are the
/// call's parts.
pub(crate) fn any_argument(children: &[Node<'_>], test: impl Fn(Node<'_>) -> bool) -> bool {
    let Some(list) = children
        .iter()
        .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
        .and_then(|list| list.named_child(0))
    else {
        return false;
    };
    let mut cursor = list.walk();
    let any = list.named_children(&mut cursor).any(test);
    any
}

/// Returns the member an assignment sets (`$x.y = …`, `$x[0] = …`).
///
/// It is found however the grammar wraps it. The answer is `None` when it sets
/// a variable.
pub(crate) fn assigned_target(node: Node<'_>) -> Option<Node<'_>> {
    let mut left = node.named_child(0)?;
    if left.kind() == node_kinds::LEFT_ASSIGNMENT_EXPRESSION {
        left = left.named_child(0)?;
    }
    let left = unwrap(left);
    matches!(
        left.kind(),
        node_kinds::MEMBER_ACCESS | node_kinds::ELEMENT_ACCESS
    )
    .then_some(left)
}
