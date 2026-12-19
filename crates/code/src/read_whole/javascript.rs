//! JavaScript code read whole.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::parse_budget::{Budget, Parsed};
use crate::{walk, Ancestor};

use super::{has_statement, plain_name, shallow, text, MemberUse};
use crate::javascript::node_kinds;

/// The calls of a name alone that only compute.
pub(super) const JAVASCRIPT_CALLS: [&str; 7] = [
    "parseInt",
    "parseFloat",
    "String",
    "Number",
    "Boolean",
    "isNaN",
    "isFinite",
];

/// The objects whose members the code may use, and the names it may not set.
pub(super) const JAVASCRIPT_MODULES: [&str; 3] = ["console", "JSON", "Math"];

/// The methods of a string, a list or a regular expression the code may call.
pub(super) const JAVASCRIPT_METHODS: [&str; 33] = [
    "toString",
    "toUpperCase",
    "toLowerCase",
    "trim",
    "trimStart",
    "trimEnd",
    "split",
    "join",
    "slice",
    "substring",
    "indexOf",
    "lastIndexOf",
    "includes",
    "startsWith",
    "endsWith",
    "replace",
    "replaceAll",
    "repeat",
    "padStart",
    "padEnd",
    "concat",
    "charAt",
    "charCodeAt",
    "push",
    "pop",
    "shift",
    "unshift",
    "reverse",
    "sort",
    "at",
    "toFixed",
    "test",
    "match",
];

/// Whether `object.name` is a member of `console`, `JSON` or `Math` the code
/// may use.
pub(super) fn javascript_member(object: &str, name: &str, used: MemberUse) -> bool {
    let called = used == MemberUse::Called;
    match object {
        "console" => called && matches!(name, "log" | "error" | "warn" | "info" | "debug"),
        "JSON" => called && matches!(name, "stringify" | "parse"),
        "Math" => matches!(
            name,
            "abs"
                | "ceil"
                | "floor"
                | "round"
                | "max"
                | "min"
                | "pow"
                | "sqrt"
                | "trunc"
                | "sign"
                | "cbrt"
                | "hypot"
                | "log"
                | "log2"
                | "log10"
                | "exp"
                | "sin"
                | "cos"
                | "tan"
                | "atan"
                | "atan2"
                | "random"
                | "PI"
                | "E"
        ),
        _ => false,
    }
}

pub(super) fn javascript(code: &str, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = crate::javascript::parse(budget, code) else {
        return false;
    };
    let root = tree.root_node();
    if !has_statement(root, node_kinds::COMMENT) {
        return false;
    }
    let mut assigned = HashSet::new();
    let mut clean = true;
    walk(budget, root, |node, _, _| {
        let name = match node.kind() {
            node_kinds::VARIABLE_DECLARATOR => node.child_by_field_name("name"),
            node_kinds::ASSIGNMENT_EXPRESSION | node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION => {
                node.child_by_field_name("left")
            }
            node_kinds::UPDATE_EXPRESSION => node.child_by_field_name("argument"),
            _ => None,
        };
        if let Some(name) = name.filter(|name| name.kind() == node_kinds::IDENTIFIER) {
            let name = text(name, code);
            clean &= plain_name(name)
                && !name.starts_with('_')
                && !JAVASCRIPT_CALLS.contains(&name)
                && !JAVASCRIPT_MODULES.contains(&name);
            assigned.insert(name.to_string());
        }
        clean
    });
    if !clean {
        return false;
    }
    let mut whole = true;
    walk(budget, root, |node, field, above| {
        whole = shallow(above) && javascript_node(node, field, above, code, &assigned);
        whole
    });
    whole
}

#[allow(clippy::too_many_lines, reason = "a table of node kinds, one arm each")]
pub(super) fn javascript_node(
    node: Node<'_>,
    field: Option<&str>,
    above: &[Ancestor<'_>],
    code: &str,
    assigned: &HashSet<String>,
) -> bool {
    // A token (`(`, `,`, an operator) is the business of the node it is in.
    if !node.is_named() {
        return true;
    }
    let parent = above.last().map(|ancestor| ancestor.node.kind());
    match node.kind() {
        node_kinds::PROGRAM
        | node_kinds::COMMENT
        | node_kinds::EXPRESSION_STATEMENT
        | node_kinds::LEXICAL_DECLARATION
        | node_kinds::VARIABLE_DECLARATION
        | node_kinds::IF_STATEMENT
        | node_kinds::ELSE_CLAUSE
        | node_kinds::PARENTHESIZED_EXPRESSION
        | node_kinds::SEQUENCE_EXPRESSION
        | node_kinds::TERNARY_EXPRESSION
        | node_kinds::BINARY_EXPRESSION
        | node_kinds::NUMBER
        | node_kinds::STRING
        | node_kinds::STRING_FRAGMENT
        | node_kinds::ESCAPE_SEQUENCE
        | node_kinds::TEMPLATE_STRING
        | node_kinds::TEMPLATE_SUBSTITUTION
        | node_kinds::REGEX
        | node_kinds::REGEX_PATTERN
        | node_kinds::REGEX_FLAGS
        | node_kinds::TRUE
        | node_kinds::FALSE
        | node_kinds::NULL
        | node_kinds::UNDEFINED
        | node_kinds::ARRAY
        | node_kinds::OBJECT
        | node_kinds::PAIR
        | node_kinds::ARGUMENTS
        | node_kinds::OPTIONAL_CHAIN => true,
        node_kinds::STATEMENT_BLOCK => {
            let mut cursor = node.walk();
            let filled = node
                .named_children(&mut cursor)
                .any(|child| child.kind() != node_kinds::COMMENT);
            filled
                && matches!(
                    parent,
                    Some(node_kinds::IF_STATEMENT | node_kinds::ELSE_CLAUSE)
                )
        }
        node_kinds::VARIABLE_DECLARATOR => node
            .child_by_field_name("name")
            .is_some_and(|name| name.kind() == node_kinds::IDENTIFIER),
        node_kinds::ASSIGNMENT_EXPRESSION | node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION => node
            .child_by_field_name("left")
            .is_some_and(|left| left.kind() == node_kinds::IDENTIFIER),
        node_kinds::UPDATE_EXPRESSION => node
            .child_by_field_name("argument")
            .is_some_and(|argument| argument.kind() == node_kinds::IDENTIFIER),
        node_kinds::UNARY_EXPRESSION => {
            node.child_by_field_name("operator")
                .is_some_and(|operator| {
                    matches!(text(operator, code), "!" | "-" | "+" | "~" | "typeof")
                })
        }
        node_kinds::PROPERTY_IDENTIFIER => javascript_property(node, field, parent, code),
        node_kinds::SHORTHAND_PROPERTY_IDENTIFIER => {
            let name = text(node, code);
            plain_name(name) && assigned.contains(name)
        }
        node_kinds::IDENTIFIER => javascript_identifier(node, field, parent, code, assigned),
        node_kinds::MEMBER_EXPRESSION => javascript_member_node(node, field, parent, code),
        node_kinds::SUBSCRIPT_EXPRESSION => node
            .child_by_field_name("index")
            .is_some_and(|index| index.kind() == node_kinds::NUMBER),
        node_kinds::CALL_EXPRESSION => {
            node.child_by_field_name("function")
                .is_some_and(|function| {
                    matches!(
                        function.kind(),
                        node_kinds::IDENTIFIER | node_kinds::MEMBER_EXPRESSION
                    )
                })
        }
        _ => false,
    }
}

/// Whether a property name is one the reading allows.
///
/// It may come after a dot or as a key.
fn javascript_property(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
) -> bool {
    let name = text(node, code);
    plain_name(name)
        && match (parent, field) {
            (Some(node_kinds::MEMBER_EXPRESSION), Some("property")) => true,
            (Some(node_kinds::PAIR), Some("key")) => {
                !name.starts_with('_') && !matches!(name, "constructor" | "prototype")
            }
            _ => false,
        }
}

/// Whether a name is one the reading allows.
///
/// Such a name is a known call or module, or a name the code assigned.
fn javascript_identifier(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
    assigned: &HashSet<String>,
) -> bool {
    let name = text(node, code);
    plain_name(name)
        && match (parent, field) {
            (Some(node_kinds::CALL_EXPRESSION), Some("function")) => {
                JAVASCRIPT_CALLS.contains(&name) && !assigned.contains(name)
            }
            (Some(node_kinds::MEMBER_EXPRESSION), Some("object")) => {
                JAVASCRIPT_MODULES.contains(&name) || assigned.contains(name)
            }
            (Some(node_kinds::VARIABLE_DECLARATOR), Some("name")) => true,
            _ => assigned.contains(name),
        }
}

/// Whether a member expression is a known module's member, a known method
/// called, or `length`.
fn javascript_member_node(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
) -> bool {
    let (Some(object), Some(property)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("property"),
    ) else {
        return false;
    };
    let name = text(property, code);
    let used = if parent == Some(node_kinds::CALL_EXPRESSION) && field == Some("function") {
        MemberUse::Called
    } else {
        MemberUse::Read
    };
    if property.kind() != node_kinds::PROPERTY_IDENTIFIER || name.starts_with('_') {
        return false;
    }
    if object.kind() == node_kinds::IDENTIFIER && JAVASCRIPT_MODULES.contains(&text(object, code)) {
        return javascript_member(text(object, code), name, used);
    }
    if used == MemberUse::Called {
        JAVASCRIPT_METHODS.contains(&name)
    } else {
        name == "length"
    }
}
