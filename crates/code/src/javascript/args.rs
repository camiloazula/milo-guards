//! The arguments of a JavaScript call, and the small helpers that read them.

use tree_sitter::Node;

use crate::Ancestor;

use super::call_kinds::{kind, JavaScriptCallKind};
use super::node_kinds;

/// Whether a node of this kind is a function or a class.
///
/// A name set to one is something to call.
pub(super) fn is_function(kind: &str) -> bool {
    matches!(
        kind,
        node_kinds::ARROW_FUNCTION
            | node_kinds::FUNCTION_EXPRESSION
            | node_kinds::GENERATOR_FUNCTION
            | node_kinds::CLASS
    )
}

/// The argument a `require` call names its module in, when there is one.
pub(super) struct Source<'t>(pub(super) Option<Node<'t>>);

/// Returns the argument that names the module when a call to `name` is a
/// `require`.
///
/// That includes `process.getBuiltinModule`, Bun's `import.meta.require`,
/// `require.call(this, 'fs')` and `require.apply(this, ['fs'])`. It is `None`
/// when the call is not one. It is a [`Source`] with no node when the module is
/// not an argument the reader can find.
pub(super) fn require_source<'t>(
    name: Option<&str>,
    args: &JavaScriptArgs<'t>,
) -> Option<Source<'t>> {
    let name = name?;
    if kind(name) == Some(JavaScriptCallKind::Require) {
        return Some(Source(args.get(0)));
    }
    if let Some(base) = name.strip_suffix(".call") {
        if kind(base) == Some(JavaScriptCallKind::Require) {
            return Some(Source(args.get(1)));
        }
    }
    if let Some(base) = name.strip_suffix(".apply") {
        if kind(base) == Some(JavaScriptCallKind::Require) {
            return Some(Source(
                args.get(1)
                    .filter(|list| list.kind() == node_kinds::ARRAY)
                    .and_then(|list| list.named_child(0)),
            ));
        }
    }
    None
}

/// Whether the value of an expression is used.
///
/// It is used unless it is a statement of its own.
pub(super) fn value_used(above: &[Ancestor<'_>]) -> bool {
    above
        .iter()
        .rev()
        .find(|parent| parent.node.kind() != node_kinds::PARENTHESIZED_EXPRESSION)
        .is_some_and(|parent| parent.node.kind() != node_kinds::EXPRESSION_STATEMENT)
}

/// The arguments of a call.
pub(super) struct JavaScriptArgs<'t> {
    pub(super) positional: Vec<Node<'t>>,
    /// Whether a spread (`...args`) may stand for any argument.
    pub(super) splat: bool,
    /// How many arguments come before the first spread.
    ///
    /// A path joined from them is known only up to there.
    pub(super) splat_at: Option<usize>,
}

impl<'t> JavaScriptArgs<'t> {
    pub(super) fn read(call: Node<'t>) -> Self {
        let mut args = Self {
            positional: Vec::new(),
            splat: false,
            splat_at: None,
        };
        let Some(list) = call.child_by_field_name("arguments") else {
            return args;
        };
        if list.kind() == node_kinds::TEMPLATE_STRING {
            args.positional.push(list);
            return args;
        }
        let mut cursor = list.walk();
        for child in list.named_children(&mut cursor) {
            match child.kind() {
                node_kinds::SPREAD_ELEMENT => {
                    args.splat = true;
                    args.splat_at.get_or_insert(args.positional.len());
                }
                node_kinds::COMMENT => {}
                _ => args.positional.push(child),
            }
        }
        args
    }

    pub(super) fn get(&self, at: usize) -> Option<Node<'t>> {
        self.positional.get(at).copied()
    }
}
