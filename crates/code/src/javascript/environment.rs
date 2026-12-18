//! JavaScript code that changes the environment or a global member.

use tree_sitter::Node;

use crate::parse_budget::MAX_TREE_DEPTH;
use crate::{environment, Act};

use super::args::JavaScriptArgs;
use super::call_kinds::BUILTIN_CLASSES;
use super::node_kinds;
use super::JavaScriptReader;

impl JavaScriptReader<'_> {
    /// Stops the reader at an assignment that changes what the modelled calls
    /// do.
    ///
    /// They are an assignment, also augmented, to a member of a module or of a
    /// name bound to one. Members of `process`, `Deno` or `Bun`, of a builtin
    /// class or its `prototype`, and any `__proto__` count too (`path.resolve =
    /// f`, `String.prototype.concat = f`).
    pub(super) fn member_assignment(&mut self, node: Node<'_>) {
        if let Some(left) = node.child_by_field_name("left") {
            if self.assigns_to_global_member(left, 0) {
                self.reading.unread(self.text(node));
            }
        }
    }

    /// Whether `node` is the environment of the process itself.
    pub(super) fn is_environment(&mut self, node: Node<'_>) -> bool {
        matches!(
            self.qualified(node, 0).as_deref(),
            Some("process.env" | "Bun.env")
        )
    }

    /// Reads an assignment to `process.env`, or to a member of it.
    ///
    /// It changes the environment of every program the code starts after.
    pub(super) fn environment_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.child_by_field_name("left") else {
            return;
        };
        let object = match left.kind() {
            node_kinds::MEMBER_EXPRESSION | node_kinds::SUBSCRIPT_EXPRESSION => {
                left.child_by_field_name("object")
            }
            _ => None,
        };
        if self.is_environment(left) || object.is_some_and(|object| self.is_environment(object)) {
            self.reading.acts.push(Act::Environment);
        }
    }

    /// Wraps the acts of a call given an `env` option in an [`Act::Started`].
    ///
    /// They are not wrapped when the environment is written out whole: every
    /// name and value known, and no name the shell side judges.
    pub(super) fn wrap_in_env(&mut self, args: &JavaScriptArgs<'_>, before: usize) {
        let mut judged = false;
        for options in args
            .positional
            .iter()
            .filter(|node| node.kind() == node_kinds::OBJECT)
        {
            let mut cursor = options.walk();
            let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
            if members.iter().any(|member| {
                member.kind() == node_kinds::SHORTHAND_PROPERTY_IDENTIFIER
                    && self.text(*member) == "env"
            }) {
                judged = true;
            }
            if let Some(env) = self.property(*options, "env") {
                judged |= self.sets_judged_environment(env);
            }
        }
        if judged {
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
            node_kinds::NULL | node_kinds::UNDEFINED => false,
            node_kinds::OBJECT => {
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
                        .and_then(|key| match key.kind() {
                            node_kinds::PROPERTY_IDENTIFIER => Some(self.text(key).to_string()),
                            node_kinds::STRING => self.literal(key),
                            _ => None,
                        });
                    let value = member
                        .child_by_field_name("value")
                        .and_then(|value| self.literal(value));
                    match (name, value) {
                        (Some(name), Some(_)) => crate::judged_variable(&name),
                        _ => true,
                    }
                })
            }
            _ => true,
        }
    }

    /// Whether `target` is a member of such an object.
    ///
    /// A few members of `process` change nothing the reader models, so they
    /// do not count. They are `process.exitCode`, `process.title`, and a
    /// variable of `process.env` that is not a folder.
    pub(super) fn assigns_to_global_member(&mut self, target: Node<'_>, level: usize) -> bool {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return false;
        }
        let (object, member) = match target.kind() {
            node_kinds::PARENTHESIZED_EXPRESSION => {
                return target
                    .named_child(0)
                    .is_some_and(|inner| self.assigns_to_global_member(inner, level + 1));
            }
            node_kinds::MEMBER_EXPRESSION => (
                target.child_by_field_name("object"),
                target
                    .child_by_field_name("property")
                    .map(|property| self.text(property).to_string()),
            ),
            node_kinds::SUBSCRIPT_EXPRESSION => {
                let index = target
                    .child_by_field_name("index")
                    .and_then(|index| self.literal(index));
                (target.child_by_field_name("object"), index)
            }
            _ => return false,
        };
        let Some(object) = object else {
            return false;
        };
        if !self.is_global_object(object, level + 1) {
            return false;
        }
        let name = self.qualified(object, 0);
        !match (name.as_deref(), member.as_deref()) {
            (Some("process"), Some("exitCode" | "title")) | (Some("module"), Some("exports")) => {
                true
            }
            (Some("module.exports"), _) => true,
            (Some("process.env"), Some(variable)) => environment(variable).is_none(),
            _ => false,
        }
    }

    /// Whether `object` is a module, the global object, or something like it.
    ///
    /// It counts:
    /// - a module, or a name bound to one;
    /// - `process`, `Deno` or `Bun`;
    /// - the global object;
    /// - a builtin class, or a `prototype` of one;
    /// - a `__proto__` or `Object.getPrototypeOf(…)` of anything.
    pub(super) fn is_global_object(&mut self, object: Node<'_>, level: usize) -> bool {
        // A `__proto__` anywhere in the chain is a builtin prototype once it
        // is reached from a value (`''.__proto__`).
        let mut at = object;
        for _ in 0..MAX_TREE_DEPTH {
            let next = match at.kind() {
                node_kinds::MEMBER_EXPRESSION => {
                    if at
                        .child_by_field_name("property")
                        .is_some_and(|property| self.text(property) == "__proto__")
                    {
                        return true;
                    }
                    at.child_by_field_name("object")
                }
                node_kinds::SUBSCRIPT_EXPRESSION => {
                    let index = at
                        .child_by_field_name("index")
                        .and_then(|index| self.literal(index));
                    if index.as_deref() == Some("__proto__") {
                        return true;
                    }
                    at.child_by_field_name("object")
                }
                node_kinds::PARENTHESIZED_EXPRESSION => at.named_child(0),
                _ => None,
            };
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
        if let Some(name) = self.qualified(object, level) {
            let root = name.split('.').next().unwrap_or(&name);
            return self.is_module(&name)
                || self.is_module(root)
                || BUILTIN_CLASSES.contains(&root);
        }
        object.kind() == node_kinds::CALL_EXPRESSION
            && object
                .child_by_field_name("function")
                .and_then(|function| self.qualified(function, level))
                .is_some_and(|function| {
                    matches!(
                        function.as_str(),
                        "Object.getPrototypeOf" | "Reflect.getPrototypeOf"
                    )
                })
    }

    /// Reads a call that defines a member of its first argument.
    ///
    /// Examples are `Object.defineProperty(String.prototype, …)`,
    /// `Object.assign(path, …)`, `Reflect.set(fs, …)` and
    /// `Object.setPrototypeOf(…)`. Each is an assignment to a member of the
    /// first argument. When that is a module or a builtin prototype, it is
    /// code the reader does not follow.
    pub(super) fn member_definition(&mut self, call: Node<'_>) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        let defines = self.qualified(function, 0).is_some_and(|name| {
            matches!(
                name.as_str(),
                "Object.defineProperty"
                    | "Object.defineProperties"
                    | "Object.assign"
                    | "Object.setPrototypeOf"
                    | "Reflect.set"
                    | "Reflect.defineProperty"
                    | "Reflect.setPrototypeOf"
            )
        });
        if !defines {
            return;
        }
        let args = JavaScriptArgs::read(call);
        let into_global = match args.positional.first().copied() {
            Some(first) => args.splat_at == Some(0) || self.is_global_object(first, 0),
            None => args.splat,
        };
        if into_global {
            self.reading.unread(self.text(call));
        }
    }
}
