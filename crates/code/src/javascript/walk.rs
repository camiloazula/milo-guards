//! The walk over the syntax tree and the names each node uses.

use tree_sitter::Node;

use crate::{walk, Ancestor};

use super::call_kinds::{kind, readable_member, JavaScriptCallKind, ROOTS};
use super::node_kinds;
use super::JavaScriptReader;

impl JavaScriptReader<'_> {
    /// Reads every node under `root`, once the names `require`, `import` and
    /// destructuring bound are known.
    ///
    /// The walk stops once the code is found to nest too deeply to read: the
    /// line is unreadable whatever else is in it.
    pub(super) fn walk_all(&mut self, root: Node<'_>) {
        self.collect_constants(root);
        self.cache.forget();
        self.cache.walking = true;
        walk(self.budget, root, |node, field, above| {
            // A name written with an escape (`\u0072mSync`) is the name it
            // spells; the reader does not decode it, so it follows none.
            if node.kind().ends_with("identifier") && self.text(node).contains('\\') {
                self.reading.unread(self.text(node));
            }
            match node.kind() {
                node_kinds::IMPORT_STATEMENT | node_kinds::EXPORT_STATEMENT => {
                    self.module_source(node);
                }
                node_kinds::CALL_EXPRESSION | node_kinds::NEW_EXPRESSION => {
                    self.member_definition(node);
                    self.call(node, field, above);
                }
                node_kinds::ASSIGNMENT_EXPRESSION | node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION => {
                    self.member_assignment(node);
                    self.environment_assignment(node);
                }
                node_kinds::MEMBER_EXPRESSION
                | node_kinds::IDENTIFIER
                | node_kinds::SHORTHAND_PROPERTY_IDENTIFIER
                | node_kinds::SUBSCRIPT_EXPRESSION => self.reference(node, field, above),
                // `with (require('fs')) rmSync(…)`: every name in the block
                // may be a member of the object.
                node_kinds::WITH_STATEMENT => self.reading.unread(self.text(node)),
                _ => {}
            }
            if node.kind() == node_kinds::SUBSCRIPT_EXPRESSION {
                self.subscript(node);
            }
            !self.reading.deep
        });
    }

    /// Whether a module is put where the reader loses it.
    ///
    /// The reader keeps a module in these places:
    /// - the object of a member (`fs.rmSync`);
    /// - the value of a name it records (`const fs = require('fs')`), also in
    ///   a chain or a destructuring;
    /// - a name being set;
    /// - under `typeof`;
    /// - a statement of its own.
    ///
    /// Anywhere else loses it. It may be handed to a call, held in an array or
    /// an object, returned or looped over. Then it may come back under a name
    /// the reader does not follow (`(f => f.rmSync(…))(require('fs'))`).
    pub(super) fn escapes<'t>(
        &self,
        node: Node<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) -> bool {
        let mut field = field;
        let mut at = above.len();
        while let Some(parent) = at.checked_sub(1).and_then(|index| above.get(index)) {
            let is = |name: &str| field == Some(name);
            let names = |parent: &Ancestor<'t>, side: &str| {
                parent.node.child_by_field_name(side).is_some_and(|name| {
                    matches!(
                        name.kind(),
                        node_kinds::IDENTIFIER | node_kinds::OBJECT_PATTERN
                    )
                })
            };
            match parent.node.kind() {
                node_kinds::PARENTHESIZED_EXPRESSION | node_kinds::AWAIT_EXPRESSION => {
                    field = parent.field;
                    at -= 1;
                }
                node_kinds::MEMBER_EXPRESSION | node_kinds::SUBSCRIPT_EXPRESSION => {
                    return !is("object")
                }
                node_kinds::EXPRESSION_STATEMENT => return false,
                node_kinds::VARIABLE_DECLARATOR => return !(is("value") && names(parent, "name")),
                node_kinds::ASSIGNMENT_EXPRESSION => {
                    return !(is("left") || (is("right") && names(parent, "left")));
                }
                node_kinds::UNARY_EXPRESSION => {
                    return !self.text(parent.node).starts_with("typeof")
                }
                _ => return true,
            }
        }
        let _ = node;
        false
    }

    /// Returns the value of the property `key` of an object literal.
    pub(super) fn property<'t>(&mut self, object: Node<'t>, key: &str) -> Option<Node<'t>> {
        let mut cursor = object.walk();
        let pairs: Vec<Node<'t>> = object.named_children(&mut cursor).collect();
        pairs.into_iter().find_map(|pair| {
            let name = pair.child_by_field_name("key")?;
            let name = match name.kind() {
                node_kinds::PROPERTY_IDENTIFIER => self.text(name).to_string(),
                _ => self.literal(name)?,
            };
            (pair.kind() == node_kinds::PAIR && name == key)
                .then(|| pair.child_by_field_name("value"))
                .flatten()
        })
    }

    /// Reads a name or property used without being called.
    ///
    /// It is an alias of a call the reader cannot follow, or a module put where
    /// it is lost.
    pub(super) fn reference<'t>(
        &mut self,
        node: Node<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) {
        let Some(parent) = above.last() else {
            return;
        };
        let is = |name: &str| field == Some(name);
        let skipped = match parent.node.kind() {
            node_kinds::CALL_EXPRESSION => is("function"),
            node_kinds::NEW_EXPRESSION => is("constructor"),
            node_kinds::MEMBER_EXPRESSION => is("property"),
            node_kinds::VARIABLE_DECLARATOR => is("name"),
            // A name a pattern or a parameter list sets is not a use of it.
            node_kinds::PAIR_PATTERN
            | node_kinds::ASSIGNMENT_PATTERN
            | node_kinds::CATCH_CLAUSE => is("value") || is("left") || is("parameter"),
            node_kinds::ARRAY_PATTERN | node_kinds::REST_PATTERN => true,
            // What an `import` binds.
            node_kinds::IMPORT_CLAUSE
            | node_kinds::NAMESPACE_IMPORT
            | node_kinds::IMPORT_SPECIFIER => true,
            node_kinds::ASSIGNMENT_EXPRESSION => {
                is("left") && node.kind() != node_kinds::MEMBER_EXPRESSION
            }
            node_kinds::FUNCTION_DECLARATION
            | node_kinds::FUNCTION_EXPRESSION
            | node_kinds::CLASS_DECLARATION
            | node_kinds::FORMAL_PARAMETERS
            | node_kinds::PAIR
            | node_kinds::OBJECT_PATTERN
            | node_kinds::ARROW_FUNCTION => {
                is("name") || is("alias") || is("key") || is("left") || is("parameter")
            }
            _ => false,
        };
        if skipped {
            return;
        }
        let Some(name) = self.qualified(node, 0) else {
            return;
        };
        // `$` of execa is called as it is, and `$.sync` is the call the
        // reader looks at: the object it is a member of is not the call.
        // The same for `cross-spawn`, which is itself a call and has `spawn`
        // and `sync` members: `spawn.sync(…)` is read as the call it is. Not
        // so for any other member of a function (`spawn.call(null, 'rm')`,
        // `.apply`, `.bind`): the program it starts is not read.
        if matches!(
            name.as_str(),
            "cross-spawn" | "cross-spawn.default" | "execa.$"
        ) && parent.node.kind() == node_kinds::MEMBER_EXPRESSION
            && is("object")
            && parent
                .node
                .child_by_field_name("property")
                .is_some_and(|property| readable_member(&name, self.text(property)))
        {
            return;
        }
        if kind(&name).is_some_and(|kind| kind != JavaScriptCallKind::Require)
            || (self.is_module(&name) && self.escapes(node, field, above))
        {
            self.reading.unread(self.text(node));
        }
    }

    /// Notes a member looked up by a dynamic name, such as `fs[name](…)`.
    ///
    /// The object's members delete, write and run.
    pub(super) fn subscript(&mut self, node: Node<'_>) {
        let (Some(object), Some(index)) = (
            node.child_by_field_name("object"),
            node.child_by_field_name("index"),
        ) else {
            return;
        };
        if self.literal(index).is_some() {
            return;
        }
        let Some(name) = self.qualified(object, 0) else {
            return;
        };
        if ROOTS.contains(&name.as_str()) {
            self.reading.unread(self.text(node));
        }
    }
}
