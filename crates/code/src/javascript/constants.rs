//! The strings and names the JavaScript code binds, found before the walk.

use std::collections::HashMap;

use tree_sitter::Node;

use crate::constants::{Bindings, CodeScope};
use crate::parse_budget::Parsed;
use crate::{parse_budget, MAX_ROUNDS};

use super::args::{is_function, JavaScriptArgs};
use super::call_kinds::{kind, JavaScriptCallKind, GLOBAL, THIS};
use super::node_kinds;
use super::{end_hashbang, parse, JavaScriptReader};

/// The names one node binds, for [`JavaScriptReader::bindings`].
#[derive(Default)]
struct Bound {
    names: Vec<String>,
    /// Whether the name is read by `note_round` when it is one identifier.
    read: bool,
    /// Whether the name is set to a function.
    callable: bool,
}

/// What a declaration, an assignment or a loop sets a name to, for
/// [`JavaScriptReader::note_round`].
struct JavaScriptValuesSet {
    /// The strings, each in turn for a loop.
    values: Vec<String>,
    /// Whether every value is a string the reader gives whole.
    whole: bool,
}

impl JavaScriptReader<'_> {
    /// Notes each string a name is set to anywhere in the code.
    ///
    /// The strings are for the reads of files ([`Self::read_target`]). A name
    /// is set by an assignment, or by a loop over strings written out. Every
    /// string is noted, up to a number of bytes in all and a length for each
    /// ([`Constants`]). A name set to more, or to a string built from one of
    /// those, is dropped. A read of it is code the reader does not follow. A
    /// name grown in place (`k += …`) is dropped too. Whatever else the name is
    /// set to adds none.
    pub(super) fn collect_constants(&mut self, root: Node<'_>) {
        // Every way a name is bound other than the ones read below as a
        // string it is set to: those names are not worked out whole.
        let bindings = self.bindings(root, CodeScope::Top);
        if bindings.too_deep {
            self.constants.mark_all_unresolved();
        }
        self.bound.extend(bindings.all);
        for name in bindings.loose {
            self.constants.mark(&name);
        }
        let mut found = Vec::new();
        parse_budget::for_each_node(self.budget, root, |node| match node.kind() {
            node_kinds::VARIABLE_DECLARATOR
            | node_kinds::ASSIGNMENT_EXPRESSION
            | node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION
            | node_kinds::FOR_IN_STATEMENT => {
                found.push(node);
            }
            _ => {}
        });
        let ends = parse_budget::chain_ends(&found, node_kinds::ASSIGNMENT_EXPRESSION);
        // A name found to be unresolved after a value was worked out from it
        // makes that value stale: the strings are noted again, with it
        // unresolved. Each round marks one more name, so they settle; if they
        // do not within a few, every name is unresolved.
        let mut round = 0;
        loop {
            if round == MAX_ROUNDS {
                self.constants.mark_all_unresolved();
            }
            self.constants.start_round();
            self.note_round(&found, &ends);
            if !self.constants.stale() || round == MAX_ROUNDS {
                break;
            }
            round += 1;
        }
    }

    /// Runs one round of noting the strings the names are set to
    /// ([`Self::collect_constants`]).
    pub(super) fn note_round<'t>(&mut self, found: &[Node<'t>], ends: &HashMap<usize, Node<'t>>) {
        self.cache.constants_on = true;
        for &node in found {
            self.note_binding(node, ends);
        }
        self.cache.constants_on = false;
    }

    /// Notes the strings one declaration, assignment or loop `node` sets its
    /// name to, for [`Self::note_round`].
    fn note_binding<'t>(&mut self, node: Node<'t>, ends: &HashMap<usize, Node<'t>>) {
        let looped = node.kind() == node_kinds::FOR_IN_STATEMENT;
        let (name, value) = if node.kind() == node_kinds::VARIABLE_DECLARATOR {
            (
                node.child_by_field_name("name"),
                node.child_by_field_name("value"),
            )
        } else {
            (
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            )
        };
        let (Some(mut name), Some(mut value)) = (name, value) else {
            return;
        };
        // `(x) = …`
        while name.kind() == node_kinds::PARENTHESIZED_EXPRESSION {
            let Some(inner) = name.named_child(0) else {
                break;
            };
            name = inner;
        }
        if name.kind() != node_kinds::IDENTIFIER {
            return;
        }
        let name = self.text(name);
        if node.kind() == node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION {
            // `k += '/id_rsa'`: a string the reader does not work out.
            self.constants.mark(name);
            self.constants.drop_name(name);
            return;
        }
        // `a = b = 'x'` sets `a` to the string too.
        value = parse_budget::chain_end(value, node_kinds::ASSIGNMENT_EXPRESSION, ends);
        self.constants.lost = false;
        let set = self.values_set(value, looped);
        if std::mem::take(&mut self.constants.lost) {
            self.constants.mark(name);
            self.constants.drop_name(name);
            return;
        }
        if !set.whole {
            self.constants.mark(name);
        }
        for value in set.values {
            self.constants.note(name, value);
        }
    }

    /// Returns the strings `value` sets a name to.
    ///
    /// For a loop (`for (const f of ['a', 'b'])`) these are each in turn.
    fn values_set(&mut self, value: Node<'_>, looped: bool) -> JavaScriptValuesSet {
        let mut set = JavaScriptValuesSet {
            values: Vec::new(),
            whole: true,
        };
        if !looped {
            for parts in self.all_parts(value) {
                set.whole &= parts.whole;
                set.values.extend(parts.value());
            }
        } else if value.kind() == node_kinds::ARRAY {
            let mut cursor = value.walk();
            let items: Vec<Node<'_>> = value.named_children(&mut cursor).collect();
            for item in items {
                if item.kind() == node_kinds::COMMENT {
                    continue;
                }
                for parts in self.all_parts(item) {
                    set.whole &= parts.whole;
                    set.values.extend(parts.value());
                }
            }
        } else {
            set.whole = false;
        }
        set
    }

    /// Collects the names a binding pattern sets.
    ///
    /// Examples are `x`, `[x, ...y]`, `{ a: x, ...r }`, `{ x = 1 }`, and the
    /// parameters of a function. What is assigned to a property or an element
    /// binds no name.
    pub(super) fn pattern_names(&self, node: Node<'_>, out: &mut Vec<String>) {
        match node.kind() {
            node_kinds::IDENTIFIER | node_kinds::SHORTHAND_PROPERTY_IDENTIFIER_PATTERN => {
                out.push(self.text(node).to_string());
            }
            node_kinds::PAIR_PATTERN => {
                if let Some(value) = node.child_by_field_name("value") {
                    self.pattern_names(value, out);
                }
            }
            node_kinds::ASSIGNMENT_PATTERN | node_kinds::OBJECT_ASSIGNMENT_PATTERN => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.pattern_names(left, out);
                }
            }
            node_kinds::OBJECT_PATTERN
            | node_kinds::ARRAY_PATTERN
            | node_kinds::REST_PATTERN
            | node_kinds::PARENTHESIZED_EXPRESSION
            | node_kinds::FORMAL_PARAMETERS => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.pattern_names(child, out);
                }
            }
            _ => {}
        }
    }

    /// Returns every name `root` binds, and those of them that are `loose`.
    ///
    /// A loose name is not set to a string the reader can work out whole.
    /// These are loose:
    /// - an unpacking, a parameter or a `catch`;
    /// - a function or a class;
    /// - an increment;
    /// - a property of the global object;
    /// - everything bound by the literal code that `eval` runs, at any depth,
    ///   since it runs in this code's scope.
    ///
    /// A name set by a plain declaration, assignment, `for` or augmented
    /// assignment is left to [`Self::note_round`]. That reads what it is set
    /// to. In code that `eval` runs ([`CodeScope::Nested`]) every name is
    /// loose.
    pub(super) fn bindings(&mut self, root: Node<'_>, scope: CodeScope) -> Bindings {
        let mut found = Vec::new();
        parse_budget::for_each_node(self.budget, root, |node| match node.kind() {
            node_kinds::VARIABLE_DECLARATOR
            | node_kinds::ASSIGNMENT_EXPRESSION
            | node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION
            | node_kinds::FOR_IN_STATEMENT
            | node_kinds::UPDATE_EXPRESSION
            | node_kinds::FORMAL_PARAMETERS
            | node_kinds::ARROW_FUNCTION
            | node_kinds::CATCH_CLAUSE
            | node_kinds::FUNCTION_DECLARATION
            | node_kinds::GENERATOR_FUNCTION_DECLARATION
            | node_kinds::FUNCTION_EXPRESSION
            | node_kinds::GENERATOR_FUNCTION
            | node_kinds::CLASS_DECLARATION
            | node_kinds::CLASS
            | node_kinds::METHOD_DEFINITION
            | node_kinds::PAIR
            | node_kinds::CALL_EXPRESSION => {
                found.push(node);
            }
            _ => {}
        });
        let mut bindings = Bindings::default();
        for node in found {
            let Some(bound) = self.bound_by(node, &mut bindings) else {
                continue;
            };
            if bound.callable {
                self.callables.extend(bound.names.iter().cloned());
            }
            bindings.record(bound.names, scope, bound.read);
        }
        bindings
    }

    /// Returns what one node of [`Self::bindings`] binds.
    ///
    /// It binds nothing when it binds no name a read can see.
    ///
    /// It notes the methods and calls on the way, and the names bound by
    /// code a call runs. They are too deep when a name set on the global
    /// object may be any name.
    fn bound_by(&mut self, node: Node<'_>, bindings: &mut Bindings) -> Option<Bound> {
        let mut bound = Bound::default();
        match node.kind() {
            node_kinds::VARIABLE_DECLARATOR => self.declarator_bound(node, &mut bound)?,
            node_kinds::ASSIGNMENT_EXPRESSION | node_kinds::AUGMENTED_ASSIGNMENT_EXPRESSION => {
                self.assignment_bound(node, &mut bound, &mut bindings.too_deep);
            }
            node_kinds::FOR_IN_STATEMENT => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.pattern_names(left, &mut bound.names);
                    bound.read = left.kind() == node_kinds::IDENTIFIER;
                }
            }
            node_kinds::UPDATE_EXPRESSION => {
                if let Some(argument) = node.child_by_field_name("argument") {
                    self.pattern_names(argument, &mut bound.names);
                }
            }
            node_kinds::FORMAL_PARAMETERS => self.pattern_names(node, &mut bound.names),
            node_kinds::ARROW_FUNCTION | node_kinds::CATCH_CLAUSE => {
                if let Some(parameter) = node.child_by_field_name("parameter") {
                    self.pattern_names(parameter, &mut bound.names);
                }
            }
            node_kinds::FUNCTION_DECLARATION
            | node_kinds::GENERATOR_FUNCTION_DECLARATION
            | node_kinds::FUNCTION_EXPRESSION
            | node_kinds::GENERATOR_FUNCTION
            | node_kinds::CLASS_DECLARATION
            | node_kinds::CLASS => self.declared_bound(node, &mut bound),
            node_kinds::METHOD_DEFINITION | node_kinds::PAIR => {
                self.note_method(node);
                return None;
            }
            node_kinds::CALL_EXPRESSION => {
                self.call_bindings(node, bindings);
                return None;
            }
            _ => {}
        }
        Some(bound)
    }

    /// Returns the names a declarator binds.
    ///
    /// It binds nothing for `let x;`, which binds nothing a read can see.
    fn declarator_bound(&mut self, node: Node<'_>, bound: &mut Bound) -> Option<()> {
        node.child_by_field_name("value")?;
        if let Some(name) = node.child_by_field_name("name") {
            self.pattern_names(name, &mut bound.names);
            bound.read = name.kind() == node_kinds::IDENTIFIER;
        }
        bound.callable = node
            .child_by_field_name("value")
            .is_some_and(|value| is_function(value.kind()));
        Some(())
    }

    /// Collects the names an assignment sets, `deep` set when it sets any
    /// global name.
    fn assignment_bound(&mut self, node: Node<'_>, bound: &mut Bound, deep: &mut bool) {
        if let Some(left) = node.child_by_field_name("left") {
            let mut plain = left;
            while plain.kind() == node_kinds::PARENTHESIZED_EXPRESSION {
                let Some(inner) = plain.named_child(0) else {
                    break;
                };
                plain = inner;
            }
            self.pattern_names(left, &mut bound.names);
            bound.read = plain.kind() == node_kinds::IDENTIFIER;
            // `globalThis.x = …`, `this.x = …`: the global `x`;
            // `globalThis[k] = …` is any name.
            let member = matches!(
                left.kind(),
                node_kinds::MEMBER_EXPRESSION | node_kinds::SUBSCRIPT_EXPRESSION
            );
            if let Some(object) = left.child_by_field_name("object").filter(|_| member) {
                let global = self
                    .qualified(object, 0)
                    .is_some_and(|name| name == GLOBAL || name == THIS);
                if global && left.kind() == node_kinds::SUBSCRIPT_EXPRESSION {
                    *deep = true;
                } else if let Some(property) =
                    left.child_by_field_name("property").filter(|_| global)
                {
                    bound.names.push(self.text(property).to_string());
                }
            }
        }
        bound.callable = node
            .child_by_field_name("right")
            .is_some_and(|value| is_function(value.kind()));
    }

    /// Collects the name a function or class declares, noted as callable.
    ///
    /// A function's name is also noted as a method.
    fn declared_bound(&mut self, node: Node<'_>, bound: &mut Bound) {
        if let Some(name) = node.child_by_field_name("name") {
            self.pattern_names(name, &mut bound.names);
            self.callables.extend(bound.names.iter().cloned());
            if node.kind().contains("function") {
                self.methods.extend(bound.names.iter().cloned());
            }
        }
    }

    /// Notes the name of an object's or a class's method.
    ///
    /// Examples are `{ run() {} }`, a class's method, and `{ run: () => 1 }`.
    fn note_method(&mut self, node: Node<'_>) {
        let function = node.kind() == node_kinds::METHOD_DEFINITION
            || node
                .child_by_field_name("value")
                .is_some_and(|value| is_function(value.kind()));
        if !function {
            return;
        }
        if let Some(key) = node
            .child_by_field_name("name")
            .or_else(|| node.child_by_field_name("key"))
        {
            self.methods.insert(self.text(key).to_string());
        }
    }

    /// Adds what a call binds to `bindings`.
    ///
    /// It is too deep when it hands the global object over.
    fn call_bindings(&mut self, node: Node<'_>, bindings: &mut Bindings) {
        self.nested_bindings(node, bindings);
        // The global object handed to a call (`Object.assign(
        // globalThis, {…})`) may have any name set on it.
        let args = JavaScriptArgs::read(node);
        for argument in args.positional {
            bindings.too_deep |= self
                .qualified(argument, 0)
                .is_some_and(|name| name == GLOBAL);
        }
    }

    /// Adds the names literal `eval` code binds to `bindings`.
    ///
    /// The call `node` runs the code in this code's scope (`eval('x = 1')`), at
    /// any depth. They are too deep when the nesting is too deep to list them.
    pub(super) fn nested_bindings(&mut self, node: Node<'_>, bindings: &mut Bindings) {
        let Some(text) = self.eval_text(node) else {
            return;
        };
        if self.nesting + 1 >= parse_budget::MAX_DEPTH {
            bindings.too_deep = true;
            return;
        }
        let ended = end_hashbang(&text);
        let tree = match parse(self.budget, &ended) {
            Parsed::Tree(tree) => tree,
            // Code not read may bind any name.
            Parsed::Stopped => {
                bindings.too_deep = true;
                return;
            }
            // Code that does not parse raises before it runs a thing.
            Parsed::Error | Parsed::Failed => return,
        };
        let mut inner = JavaScriptReader::new(
            &ended,
            self.budget,
            self.cache.aliases.clone(),
            self.modules.clone(),
            self.nesting + 1,
        );
        let nested = inner.bindings(tree.root_node(), CodeScope::Nested);
        self.callables.extend(inner.callables);
        self.methods.extend(inner.methods);
        // Every name the nested code binds is one of this code's.
        bindings.extend(nested);
    }

    /// Returns the code an `eval` call `node` runs, if the reader works the
    /// string out.
    fn eval_text(&mut self, node: Node<'_>) -> Option<String> {
        let function = node.child_by_field_name("function")?;
        let name = self.qualified(function, 0);
        if name.as_deref().and_then(kind) != Some(JavaScriptCallKind::Eval) {
            return None;
        }
        let args = JavaScriptArgs::read(node);
        let piece = args
            .get(0)
            .filter(|piece| piece.kind() == node_kinds::STRING)?;
        self.value(piece, 0)
    }
}
