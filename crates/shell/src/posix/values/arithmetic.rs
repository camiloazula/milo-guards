//! What the walk reads from arithmetic: the names in `$((…))`, `let`, `((…))` and subscripts.

use tree_sitter::Node;

use super::ARITHMETIC_TESTS;
use crate::posix::node_kinds;
use crate::posix::PosixWalker;
use crate::{unit, variable_values, Rule};

/// The variables an arithmetic expression reads, and whether it reads a command.
pub(crate) struct ArithmeticNames {
    /// The variables it reads.
    pub(crate) names: Vec<String>,
    /// Whether it reads the output of a command, which is dynamic.
    pub(crate) reads_output: bool,
}

impl PosixWalker<'_> {
    /// Reads a `$((x))` in the body of a here-document.
    ///
    /// The grammar reads it as a command substitution of a subshell. It is
    /// arithmetic, so it is read as arithmetic as well as the command the
    /// grammar found.
    pub(super) fn misread_arithmetic(&mut self, node: Node<'_>) {
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("$((")
            .and_then(|inner| inner.strip_suffix("))"))
        else {
            return;
        };
        self.written_expression(inner, text);
    }

    /// Returns the variables an arithmetic expression at `node` reads.
    ///
    /// The output of a command (`$(( $(cat f) ))`) is dynamic. The parts read
    /// so:
    /// - a subscript reads its array, and its index is read where the walk
    ///   reaches it;
    /// - a nested `$((…))` is read where the walk reaches it;
    /// - `${#x}` is a length, and reads no value as code;
    /// - `${!x}` reads the variables the values of `x` name;
    /// - `$@` and `$*` read every positional parameter.
    pub(crate) fn arithmetic_names(&self, node: Node<'_>) -> ArithmeticNames {
        let mut found = Vec::new();
        let mut output = false;
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            let text = unit::text(&at, self.source);
            match at.kind() {
                node_kinds::COMMAND_SUBSTITUTION => {
                    output = true;
                    continue;
                }
                node_kinds::PROCESS_SUBSTITUTION => continue,
                node_kinds::ARITHMETIC_EXPANSION if at.id() != node.id() => continue,
                node_kinds::EXPANSION if text.starts_with("${#") => continue,
                node_kinds::EXPANSION if text.starts_with("${!") => {
                    found.extend(self.indirect_names(text));
                    continue;
                }
                node_kinds::SPECIAL_VARIABLE_NAME => {
                    if matches!(text, "@" | "*") {
                        found.push(variable_values::POSITIONAL.to_string());
                    }
                    continue;
                }
                node_kinds::SUBSCRIPT => {
                    if let Some(name) = at.child_by_field_name("name") {
                        found.push(unit::text(&name, self.source).to_string());
                    }
                    continue;
                }
                node_kinds::VARIABLE_NAME => {
                    found.push(text.to_string());
                    continue;
                }
                node_kinds::WORD
                | node_kinds::NUMBER
                | node_kinds::STRING_CONTENT
                | node_kinds::RAW_STRING => {
                    found.extend(variable_values::names(text));
                    continue;
                }
                // `x = 1` and `i=0` (in a `for ((…))`) set `x`, not read it.
                node_kinds::VARIABLE_ASSIGNMENT => {
                    stack.extend(at.child_by_field_name("value"));
                    continue;
                }
                node_kinds::BINARY_EXPRESSION if self.assigns(at) => {
                    stack.extend(at.child_by_field_name("right"));
                    continue;
                }
                _ => {}
            }
            let mut cursor = at.walk();
            stack.extend(at.named_children(&mut cursor));
        }
        ArithmeticNames {
            names: found,
            reads_output: output,
        }
    }

    /// Returns the variables `${!x}`, written `text`, reads: `x`, and those the values
    /// of `x` name.
    ///
    /// A listing of names (`${!x*}`) reads none.
    fn indirect_names(&self, text: &str) -> Vec<String> {
        let Some((name, rest)) = Self::parts(text) else {
            return Vec::new();
        };
        if Self::listing(&name, rest) {
            return Vec::new();
        }
        let named = self.split.variable_values().named_by(name.name);
        let mut found = vec![name.name.to_string()];
        found.extend(named);
        found
    }

    /// Whether the binary expression `node` is a plain `=`, which sets its
    /// left side.
    fn assigns(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let plain = node
            .children(&mut cursor)
            .any(|child| !child.is_named() && unit::text(&child, self.source) == "=");
        plain
    }

    /// Reads the variables arithmetic at `node` names: the code their values
    /// hold runs here.
    pub(crate) fn arithmetic(&mut self, node: Node<'_>) {
        let ArithmeticNames {
            names,
            reads_output,
        } = self.arithmetic_names(node);
        let site = unit::text(&node, self.source);
        if reads_output {
            self.split
                .problem(Rule::Unknown, variable_values::OUTPUT, Some(site));
        }
        if !names.is_empty() {
            variable_values::arithmetic(self.split, &names, site, self.depth);
        }
    }

    /// Whether `node` is `(( … ))`.
    ///
    /// The grammar holds it as a compound statement, as it does `{ …; }`.
    pub(crate) fn is_arithmetic_command(&self, node: Node<'_>) -> bool {
        node.child(0)
            .is_some_and(|open| !open.is_named() && unit::text(&open, self.source) == "((")
    }

    /// Reads the three expressions of `for ((init; test; step))`, not the body.
    pub(crate) fn arithmetic_for(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|child| {
                child.kind() != node_kinds::DO_GROUP
                    && child.kind() != node_kinds::COMPOUND_STATEMENT
            })
            .collect();
        for part in parts {
            self.arithmetic(part);
        }
    }

    /// Reads an array's subscript, outside arithmetic or in it.
    ///
    /// The index is an expression (`${a[i]}`, `a[i]=1`), unless it is `@` or
    /// `*`.
    pub(crate) fn subscript(&mut self, node: Node<'_>) {
        let Some(index) = node.child_by_field_name("index") else {
            return;
        };
        if !matches!(unit::text(&index, self.source), "@" | "*") {
            self.arithmetic(index);
        }
    }

    /// Reads `[[ a -eq b ]]` and the other arithmetic tests.
    ///
    /// They read both sides as expressions. The forms `[ … ]` and `test` read
    /// numbers only.
    pub(crate) fn arithmetic_tests(&mut self, node: Node<'_>) {
        if !unit::text(&node, self.source).starts_with("[[") {
            return;
        }
        let mut sides = Vec::new();
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if matches!(
                at.kind(),
                node_kinds::COMMAND_SUBSTITUTION | node_kinds::PROCESS_SUBSTITUTION
            ) {
                continue;
            }
            let mut cursor = at.walk();
            let arithmetic = at.kind() == node_kinds::BINARY_EXPRESSION
                && at.children(&mut cursor).any(|child| {
                    child.kind() == node_kinds::TEST_OPERATOR
                        && ARITHMETIC_TESTS.contains(&unit::text(&child, self.source))
                });
            if arithmetic {
                sides.extend(at.child_by_field_name("left"));
                sides.extend(at.child_by_field_name("right"));
            } else {
                let mut cursor = at.walk();
                stack.extend(at.named_children(&mut cursor));
            }
        }
        for side in sides {
            self.arithmetic(side);
        }
    }
}
