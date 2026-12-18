//! What a command line reads: the names it tests, unsets and reads again.

use tree_sitter::Node;

use super::{DECLARERS, SETTERS};
use crate::posix::node_kinds;
use crate::posix::PosixWalker;
use crate::unit::Arg;
use crate::variable_values::VariableValue;
use crate::{unit, variable_values, Rule};

impl PosixWalker<'_> {
    /// Finds the places `node` reads a value again as code, before the walk
    /// reads it.
    ///
    /// The answer is `true` when `node` was read here whole, and the walk is to
    /// skip it. This is kept out of the walk's own frame, which recurses for
    /// each level of the tree. So a line nested near the limit still fits the
    /// stack.
    #[inline(never)]
    pub(crate) fn reads_again(&mut self, node: Node<'_>) -> bool {
        self.set_here(node);
        match node.kind() {
            node_kinds::VARIABLE_ASSIGNMENT => self.array_keys(node),
            node_kinds::COMMAND => {
                // The assignments in front of a command are not walked as
                // nodes of their own.
                let mut cursor = node.walk();
                let prefixes: Vec<Node<'_>> = node
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() == node_kinds::VARIABLE_ASSIGNMENT)
                    .collect();
                for prefix in prefixes {
                    self.set_here(prefix);
                    self.array_keys(prefix);
                }
                self.command_reads(node);
            }
            node_kinds::DECLARATION_COMMAND => {
                let mut cursor = node.walk();
                let words: Vec<Node<'_>> = node
                    .named_children(&mut cursor)
                    .filter(|child| {
                        !matches!(
                            child.kind(),
                            node_kinds::VARIABLE_ASSIGNMENT | node_kinds::WORD
                        )
                    })
                    .collect();
                for word in words {
                    let arg = self.arg(word);
                    let site = unit::text(&word, self.source);
                    if let Some((name, _)) = arg.known().and_then(|text| text.split_once('=')) {
                        self.name_index(&Arg::Known(name.to_string()), site);
                    }
                }
            }
            node_kinds::EXPANSION => self.expansion(node),
            node_kinds::ARITHMETIC_EXPANSION => self.arithmetic(node),
            node_kinds::COMPOUND_STATEMENT if self.is_arithmetic_command(node) => {
                self.arithmetic(node);
            }
            node_kinds::SUBSCRIPT => self.subscript(node),
            node_kinds::C_STYLE_FOR_STATEMENT => self.arithmetic_for(node),
            node_kinds::TEST_COMMAND => {
                self.arithmetic_tests(node);
                self.tested_names(node);
            }
            node_kinds::UNSET_COMMAND => self.unset_names(node),
            node_kinds::COMMAND_SUBSTITUTION => {
                self.misread_arithmetic(node);
                return self.escaped_backticks(node);
            }
            _ => {}
        }
        false
    }

    /// Notes the values `node` gives variables, read where it runs.
    ///
    /// A value given to a variable with the integer attribute is read as
    /// arithmetic. One given to a reference names the variable a read of it
    /// reads.
    pub(super) fn set_here(&mut self, node: Node<'_>) {
        let Some(sets) = self.sets.remove(&node.id()) else {
            return;
        };
        for (name, value) in sets {
            if self.split.variable_values().is_integer(&name) {
                match &value {
                    VariableValue::Text(text) => {
                        variable_values::expression(self.split, text, self.depth);
                    }
                    VariableValue::Unknown(written) => self.split.problem(
                        Rule::Unknown,
                        "may run code in a value only known when it runs",
                        Some(written),
                    ),
                }
            }
            if self.split.variable_values().is_reference(&name) {
                variable_values::referenced(self.split, &value, self.depth);
            }
        }
    }

    /// Reads the key of each element of an indexed array as arithmetic.
    ///
    /// Examples are `a=([k]=v)` and `declare -a a=([k]=v)`.
    ///
    /// An associative array's keys are text.
    pub(super) fn array_keys(&mut self, assignment: Node<'_>) {
        let (Some(name), Some(array)) = (
            assignment.child_by_field_name("name"),
            assignment.child_by_field_name("value"),
        ) else {
            return;
        };
        if array.kind() != node_kinds::ARRAY
            || self
                .split
                .variable_values()
                .is_associative(&self.assigned_name(name))
        {
            return;
        }
        let mut cursor = array.walk();
        let keys: Vec<&str> = array
            .named_children(&mut cursor)
            .filter_map(|element| {
                unit::text(&element, self.source)
                    .strip_prefix('[')
                    .and_then(|keyed| keyed.split_once("]="))
                    .map(|(key, _)| key)
            })
            .collect();
        for key in keys {
            self.written_expression(key, key);
        }
    }

    /// Reads `text`, an expression as the line writes it, as arithmetic.
    ///
    /// The text has its quotes and expansions and all. Plain text is read as
    /// the code it holds and the variables it names. Text that expands reads
    /// the variables it names. The output of a substitution in it is dynamic.
    pub(super) fn written_expression(&mut self, text: &str, site: &str) {
        if text.contains(['$', '`', '\'', '"', '\\']) {
            if text.contains("$(") || text.contains('`') {
                self.split
                    .problem(Rule::Unknown, variable_values::OUTPUT, Some(site));
            }
            variable_values::arithmetic(
                self.split,
                &variable_values::names(text),
                site,
                self.depth,
            );
        } else {
            variable_values::expression(self.split, text, self.depth);
        }
    }

    /// Reads the subscript of `name` as arithmetic.
    ///
    /// The `name` is a variable named by a word a builtin reads it from (`read
    /// 'a[i]'`, `unset 'a[i]'`, `[[ -v a[i] ]]`).
    pub(super) fn name_index(&mut self, name: &Arg, site: &str) {
        let (text, known) = match name {
            Arg::Known(text) => (text.as_str(), true),
            other => (other.text(), false),
        };
        let Some(index) = text
            .split_once('[')
            .and_then(|(_, rest)| rest.strip_suffix(']'))
        else {
            return;
        };
        if matches!(index, "@" | "*") {
            return;
        }
        if known {
            variable_values::expression(self.split, index, self.depth);
        } else {
            self.written_expression(index, site);
        }
    }

    /// Notes what a command reads again.
    ///
    /// Each word of `let` is an expression. Some commands read a name with a
    /// subscript, which is arithmetic. They are `read`, `printf -v`,
    /// `getopts`, `declare` behind a wrapper, and `test -v`.
    pub(super) fn command_reads(&mut self, command: Node<'_>) {
        let Some((program, args)) = self.program(command) else {
            return;
        };
        let site = unit::text(&command, self.source);
        if program == "let" {
            for word in args {
                match self.arg(word) {
                    Arg::Known(text) => variable_values::expression(self.split, &text, self.depth),
                    _ => self.arithmetic(word),
                }
            }
        } else if SETTERS.contains(&program.as_str()) {
            for name in self.set_names(&program, &args) {
                self.name_index(&Arg::Known(name), site);
            }
        } else if DECLARERS.contains(&program.as_str()) {
            for word in args {
                if let Some((name, _)) =
                    self.arg(word).known().and_then(|text| text.split_once('='))
                {
                    self.name_index(&Arg::Known(name.to_string()), site);
                }
            }
        } else if matches!(program.as_str(), "test" | "[") {
            let mut words = args.iter();
            while let Some(word) = words.next() {
                if self.arg(*word).known() == Some("-v") {
                    if let Some(name) = words.next() {
                        let name = self.arg(*name);
                        self.name_index(&name, site);
                    }
                }
            }
        }
    }

    /// Reads the subscript of a name `[[ -v a[i] ]]` tests as arithmetic.
    pub(super) fn tested_names(&mut self, test: Node<'_>) {
        let mut names = Vec::new();
        unit::for_each_node(test, |node| {
            if node.kind() != node_kinds::UNARY_EXPRESSION {
                return;
            }
            let mut cursor = node.walk();
            let mut children = node.named_children(&mut cursor);
            let tests_set = children.next().is_some_and(|operator| {
                operator.kind() == node_kinds::TEST_OPERATOR
                    && unit::text(&operator, self.source) == "-v"
            });
            if tests_set {
                names.extend(children.next());
            }
        });
        for name in names {
            let arg = self.arg(name);
            self.name_index(&arg, unit::text(&name, self.source));
        }
    }

    /// Reads the subscript of an element `unset 'a[i]'` unsets as arithmetic.
    ///
    /// `unset -f` removes functions.
    pub(super) fn unset_names(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let words: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let functions = words.iter().any(|word| {
            let text = unit::text(word, self.source);
            text.starts_with('-') && !text.starts_with("--") && text.contains('f')
        });
        if functions {
            return;
        }
        for word in words {
            let arg = self.arg(word);
            self.name_index(&arg, unit::text(&word, self.source));
        }
    }
}
