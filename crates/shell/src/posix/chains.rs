//! What a chain of `&&` and `||` assigns, negates or ignores.

use tree_sitter::Node;

use super::lists::{first_named, is_negated};
use super::PosixWalker;
use crate::posix::node_kinds;
use crate::unit::Arg;
use crate::{unit, words::dotglob};

impl PosixWalker<'_> {
    /// Whether the `${…}` at `node` gives its variable a value when it has
    /// none.
    ///
    /// Examples are `${X:=v}`, `${X=v}` and `${X[1]:=v}`. Whether it had one is
    /// not known, so the variable is taken as set.
    pub(super) fn assigns_default(&self, node: Node<'_>) -> bool {
        let Some(inner) = unit::text(&node, self.source)
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
        else {
            return false;
        };
        let rest = inner.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let rest = match rest.strip_prefix('[') {
            Some(subscript) => subscript.split_once(']').map_or("", |(_, rest)| rest),
            None => rest,
        };
        rest.len() < inner.len() && (rest.starts_with('=') || rest.starts_with(":="))
    }

    /// Whether `node` is in arithmetic, and not in a test.
    ///
    /// In arithmetic, `(( ))` or `$(( ))`, the `=`, `++` and `--` set a
    /// variable. In a `[` or `[[` test, `=` is a comparison. Each expression
    /// passed on the way up keeps the answer (`arithmetic`). Without that, it
    /// was asked again from each operand of a chain (`x=x=…`). The walk up
    /// then took time that grows with the cube of its depth.
    pub(super) fn in_arithmetic(&mut self, node: Node<'_>) -> bool {
        let mut passed = Vec::new();
        let mut up = node.parent();
        let found = loop {
            let Some(parent) = up else {
                break false;
            };
            match parent.kind() {
                node_kinds::ARITHMETIC_EXPANSION
                | node_kinds::C_STYLE_FOR_STATEMENT
                | node_kinds::COMPOUND_STATEMENT => break true,
                node_kinds::BINARY_EXPRESSION
                | node_kinds::UNARY_EXPRESSION
                | node_kinds::POSTFIX_EXPRESSION
                | node_kinds::PARENTHESIZED_EXPRESSION
                | node_kinds::TERNARY_EXPRESSION => {}
                _ => break false,
            }
            if let Some(&known) = self.arithmetic.get(&parent.id()) {
                break known;
            }
            passed.push(parent.id());
            up = parent.parent();
        };
        self.arithmetic
            .extend(passed.into_iter().map(|id| (id, found)));
        found
    }

    /// Whether the `${…}` at `node` assigns `GLOBIGNORE` a value that is not
    /// empty.
    ///
    /// The form `${GLOBIGNORE:=x}` assigns it when it is unset or empty. The
    /// form `${GLOBIGNORE=x}` assigns it when it is unset. Whether it was is
    /// not known, so the assignment is taken as made.
    pub(super) fn assigns_ignore(&self, node: Node<'_>) -> bool {
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
            .and_then(|inner| inner.strip_prefix(dotglob::GLOBIGNORE))
        else {
            return false;
        };
        // `GLOBIGNORE[0]`: an element of it is set, and the first is read.
        let inner = match inner.strip_prefix('[') {
            Some(subscript) => subscript.split_once(']').map_or("", |(_, rest)| rest),
            None => inner,
        };
        let value = inner.strip_prefix(":=").or_else(|| inner.strip_prefix('='));
        value.is_some_and(|value| {
            dotglob::assigns_dotglob(&Arg::Unknown(format!("{}={value}", dotglob::GLOBIGNORE)))
        })
    }

    /// Collects the operands of a chain of assignments in `(( ))`, in order.
    ///
    /// Each is the text it is written in.
    ///
    /// So `x = y = 1` is `x`, `y` and `1`, however the parse nests it.
    /// Anything else is one operand.
    ///
    /// A chain nests a level for each assignment. So one at the length limit
    /// is thousands of levels deep, and the walk's depth limit does not bound
    /// this. The chain is taken apart in a loop over a stack on the heap,
    /// never by recursing. The assignments of the chain go to `links`.
    pub(super) fn chain_operands<'t>(
        &self,
        node: Node<'t>,
        out: &mut Vec<Node<'t>>,
        links: &mut Vec<usize>,
    ) {
        let mut pending = vec![node];
        while let Some(node) = pending.pop() {
            let assigning = node.kind() == node_kinds::BINARY_EXPRESSION && {
                let mut cursor = node.walk();
                let found = node
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                found.is_some_and(|operator| {
                    operator.ends_with('=') && !matches!(operator, "==" | "!=" | "<=" | ">=")
                })
            };
            match (
                assigning,
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            ) {
                // The left side is taken next, so the operands keep their
                // order.
                (true, Some(left), Some(right)) => {
                    links.push(node.id());
                    pending.push(right);
                    pending.push(left);
                }
                _ => out.push(node),
            }
        }
    }

    /// Whether an `(( ))` assignment gives `GLOBIGNORE` a value anywhere in a
    /// chain.
    ///
    /// The assignment is `node`. Examples are `GLOBIGNORE = 1` and `x =
    /// GLOBIGNORE = 1`. Every operand but the last is assigned to, and the last
    /// is the value.
    ///
    /// A chain is read whole once, from the assignment the walk reaches
    /// first. Each assignment in it is then what the whole chain is. Every
    /// operand one of them assigns to is one the chain does. So the answer is
    /// never `false` where reading it alone gave `true`. Read again from
    /// each, a chain at the length limit took time that grows with the square
    /// of its length.
    pub(super) fn assigns_in_chain(&mut self, node: Node<'_>) -> bool {
        if let Some(&found) = self.chained.get(&node.id()) {
            return found;
        }
        let mut operands = Vec::new();
        let mut links = Vec::new();
        self.chain_operands(node, &mut operands, &mut links);
        let found = operands.split_last().is_some_and(|(_, targets)| {
            targets
                .iter()
                .any(|target| unit::text(target, self.source).trim() == dotglob::GLOBIGNORE)
        });
        self.chained
            .extend(links.into_iter().map(|link| (link, found)));
        found
    }

    /// Whether `node` holds a negated command anywhere (see [`negates`]).
    ///
    /// Each list down its left side is read once for the whole line. The
    /// left side of a `||` in a chain is the whole chain before it. Read
    /// again at each `||`, `cd a || exit || …` at the length limit took a
    /// quarter of a second. A list holds one when its left side does, or
    /// anything else in it does. So the answer is the one [`negates`] gives.
    pub(super) fn negates(&mut self, node: Node<'_>) -> bool {
        let mut spine = Vec::new();
        let mut at = node;
        let mut found = loop {
            if let Some(&known) = self.negations.get(&at.id()) {
                break known;
            }
            if at.kind() != node_kinds::LIST {
                break is_negated(at);
            }
            spine.push(at);
            match first_named(at) {
                Some(left) => at = left,
                None => break false,
            }
        };
        for list in spine.into_iter().rev() {
            if !found {
                let mut cursor = list.walk();
                let rest: Vec<_> = list
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() != node_kinds::COMMENT)
                    .skip(1)
                    .collect();
                found = rest.into_iter().any(is_negated);
            }
            self.negations.insert(list.id(), found);
        }
        found
    }

    /// Whether `node` or anything in it assigns `GLOBIGNORE` with a `${…}`.
    ///
    /// The shell expands the words of a command before it expands the
    /// command's own wildcards. So `rm -rf ${GLOBIGNORE:=x}*git` has it set
    /// when `*git` is read.
    pub(super) fn holds_ignore_assignment(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node(node, |inner| {
            found |= inner.kind() == node_kinds::EXPANSION && self.assigns_ignore(inner);
        });
        found
    }
}
