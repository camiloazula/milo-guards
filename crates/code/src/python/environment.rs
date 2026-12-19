//! Python code that changes the environment, `sys.path` or a global member.

use tree_sitter::Node;

use crate::parse_budget::MAX_TREE_DEPTH;
use crate::Act;

use super::args::PythonArgs;
use super::call_kinds::{kind, PythonCallKind};
use super::methods::Entries;
use super::node_kinds;
use super::tables::BUILTIN_CLASSES;
use super::PythonReader;

impl PythonReader<'_> {
    /// Wraps the acts of a call given an `env` in an [`Act::Started`].
    ///
    /// They are not wrapped when the environment is written out whole: every
    /// name and value known, and no name the shell side judges.
    pub(super) fn wrap_in_env(&mut self, args: &PythonArgs<'_>, before: usize) {
        let Some(node) = args
            .keywords
            .iter()
            .find(|(name, _)| name == "env")
            .map(|(_, node)| *node)
        else {
            return;
        };
        if self.sets_judged_environment(node) {
            let acts = self.reading.acts.split_off(before);
            self.reading.acts.push(Act::Started(acts));
        }
    }

    /// Whether the value of an `env` option holds a variable the shell side
    /// judges.
    ///
    /// It also counts when the value is not written out whole.
    pub(super) fn sets_judged_environment(&mut self, node: Node<'_>) -> bool {
        match node.kind() {
            node_kinds::NONE => false,
            node_kinds::DICTIONARY => {
                let mut cursor = node.walk();
                let members: Vec<Node<'_>> = node
                    .named_children(&mut cursor)
                    .filter(|member| member.kind() != node_kinds::COMMENT)
                    .collect();
                members.into_iter().any(|member| {
                    if member.kind() != node_kinds::PAIR {
                        return true;
                    }
                    let name = member
                        .child_by_field_name("key")
                        .and_then(|key| self.value(key, 0));
                    let value = member
                        .child_by_field_name("value")
                        .and_then(|value| self.value(value, 0));
                    match (name, value) {
                        (Some(name), Some(_)) => crate::judged_variable(&name),
                        _ => true,
                    }
                })
            }
            _ => true,
        }
    }

    /// Reads an assignment to `os.environ`, or to a member of it.
    ///
    /// It changes the environment of every program the code starts after.
    pub(super) fn environment_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let target = if left.kind() == node_kinds::SUBSCRIPT {
            left.child_by_field_name("value")
        } else {
            Some(left)
        };
        if target.is_some_and(|target| self.qualified(target, 0).as_deref() == Some("os.environ")) {
            self.reading.acts.push(Act::Environment);
        }
    }

    /// Reads an assignment to `sys.path` that the reader does not follow.
    ///
    /// The forms are `sys.path = [...]`, `sys.path += [...]` and `sys.path[:0]
    /// = [...]`. It counts when it puts a folder outside the workspace where an
    /// import looks, or a dynamic value.
    pub(super) fn sys_path_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let target = if left.kind() == node_kinds::SUBSCRIPT {
            left.child_by_field_name("value")
        } else {
            Some(left)
        };
        let is_path = target.is_some_and(|target| {
            target.kind() == node_kinds::ATTRIBUTE
                && self.qualified(target, 0).as_deref() == Some("sys.path")
        });
        if !is_path {
            return;
        }
        let stays = node
            .child_by_field_name("right")
            .is_some_and(|right| self.entries_stay(right, Entries::List));
        if !stays {
            self.reading.unread(self.text(node));
        }
    }

    /// Stops the reader at an assignment that changes what the modelled calls
    /// do.
    ///
    /// They are an assignment to a member of a module, of a name bound to one,
    /// or of a builtin class (`os.path.join = f`, `Path.__truediv__ = f`,
    /// `str.join = f`). An augmented assignment counts, and so does the target
    /// of a `for` or a `with ... as`.
    pub(super) fn member_assignment(&mut self, node: Node<'_>) {
        let target = match node.kind() {
            node_kinds::AS_PATTERN => node.child_by_field_name("alias"),
            _ => node.child_by_field_name("left"),
        };
        if target.is_some_and(|target| self.assigns_to_global_member(target, 0)) {
            self.reading.unread(self.text(node));
        }
    }

    /// Whether `target` is a member of a module or of a builtin class.
    ///
    /// When `target` unpacks, a part of it counts.
    pub(super) fn assigns_to_global_member(&mut self, target: Node<'_>, level: usize) -> bool {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return false;
        }
        match target.kind() {
            node_kinds::ATTRIBUTE => target
                .child_by_field_name("object")
                .is_some_and(|object| self.is_global_object(object, level + 1)),
            node_kinds::PATTERN_LIST
            | node_kinds::TUPLE_PATTERN
            | node_kinds::LIST_PATTERN
            | node_kinds::LIST_SPLAT_PATTERN
            | node_kinds::PARENTHESIZED_EXPRESSION
            | node_kinds::AS_PATTERN_TARGET => {
                let mut cursor = target.walk();
                let parts: Vec<Node<'_>> = target.named_children(&mut cursor).collect();
                parts
                    .into_iter()
                    .any(|part| self.assigns_to_global_member(part, level + 1))
            }
            _ => false,
        }
    }

    /// Whether `object` is a module or a language class, or a member of one.
    ///
    /// A name bound to a module counts too.
    ///
    /// Examples are `os`, `os.path`, `p` after `p = os.path`, `Path`, `str`,
    /// `sys.modules['os']` and `__import__(name)`.
    pub(super) fn is_global_object(&mut self, object: Node<'_>, level: usize) -> bool {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return false;
        }
        if let Some(name) = self.qualified(object, 0) {
            let root = name.split('.').next().unwrap_or(&name);
            return self.is_module(&name)
                || self.is_module(root)
                || BUILTIN_CLASSES.contains(&root)
                || self.cache.aliases.contains_key(root);
        }
        match object.kind() {
            node_kinds::SUBSCRIPT => object
                .child_by_field_name("value")
                .is_some_and(|value| self.is_global_object(value, level + 1)),
            node_kinds::ATTRIBUTE | node_kinds::PARENTHESIZED_EXPRESSION => {
                let inner = if object.kind() == node_kinds::ATTRIBUTE {
                    object.child_by_field_name("object")
                } else {
                    object.named_child(0)
                };
                inner.is_some_and(|inner| self.is_global_object(inner, level + 1))
            }
            // `__import__(name)`, `importlib.import_module(name)`, `getattr`.
            node_kinds::CALL => object
                .child_by_field_name("function")
                .and_then(|function| self.qualified(function, 0))
                .as_deref()
                .and_then(kind)
                .is_some_and(|kind| {
                    matches!(kind, PythonCallKind::Import | PythonCallKind::Getattr)
                }),
            _ => false,
        }
    }
}
