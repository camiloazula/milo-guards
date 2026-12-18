//! The walk of the compound statements: tests, arithmetic, counted and apart commands.

use tree_sitter::Node;

use super::assignments::assigns_in_test;
use super::Walker;
use crate::posix::node_kinds;
use crate::unit::Stage;
use crate::{unit, words::dotglob, Rule};

impl Walker<'_> {
    /// An arithmetic or test expression of two operands, kept out of `node`,
    /// which the walk recurses through.
    #[inline(never)]
    pub(super) fn binary_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        let assigns = operator.is_some_and(|operator| {
            operator.ends_with('=') && !matches!(operator, "==" | "!=" | "<=" | ">=")
        });
        if assigns && self.assigns_in_chain(node) {
            self.split.options.hide();
        }
        // `((PATH=1))` sets a variable the interpreter after it may
        // be given.
        let assigned = assigns && self.in_arithmetic(node);
        self.split.program_env.note_assigned(assigned);
        if let (true, Some(left)) = (assigned, node.child_by_field_name("left")) {
            self.set_by_operand(left);
        }
        self.children(node, stage, level);
    }
}

impl Walker<'_> {
    /// A `${…}` expansion, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn expansion_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.assigns_ignore(node) {
            self.split.options.hide();
        }
        let assigned = self.assigns_default(node);
        self.split.program_env.note_assigned(assigned);
        self.children(node, stage, level);
    }

    /// An arithmetic operand counted up or down, or a unary expression, kept
    /// out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn counted_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let text = unit::text(&node, self.source);
        let bare = text.replace("++", "").replace("--", "");
        if bare.len() < text.len() && bare.trim() == dotglob::GLOBIGNORE {
            self.split.options.hide();
        }
        let assigned = bare.len() < text.len() && self.in_arithmetic(node);
        self.split.program_env.note_assigned(assigned);
        if assigned {
            if let Some(operand) = node.named_child(0) {
                self.set_by_operand(operand);
            }
        }
        self.children(node, stage, level);
    }

    /// A branch, a loop or a function definition, kept out of `node`, which the
    /// walk recurses through.
    #[inline(never)]
    pub(super) fn compound_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body = !matches!(
            node.kind(),
            node_kinds::IF_STATEMENT | node_kinds::CASE_STATEMENT
        );
        self.note_loop_words(node);
        let function = self.function_start(node);
        // `if true; then …; fi` runs its body: a `cd` in it is no
        // `cd` that may not have run. It is still a branch for all
        // else (the option, a definition, where a `cd` is placed).
        let taken = self.always_taken(node);
        // The variable of `for` and `select` is set for the body
        // (`for PATH in /x; do …`).
        self.split
            .program_env
            .note_assigned(node.kind() == node_kinds::FOR_STATEMENT);
        self.split.depth.enter_branches(1);
        self.split.depth.enter_always_taken(usize::from(taken));
        self.split.depth.enter_bodies(usize::from(body));
        self.split.depth.enter_repeats(usize::from(body));
        let start = self.split.loop_start();
        if body {
            self.split.begin_body();
        }
        if let Some(function) = &function {
            let here = function.here.clone();
            self.function_children(node, stage, level, &here);
        } else if node.kind() == node_kinds::FOR_STATEMENT {
            self.loop_children(node, stage, level);
        } else {
            self.children(node, stage, level);
        }
        if node.kind() == node_kinds::FOR_STATEMENT {
            self.bind_loop(node, start);
        }
        if body {
            self.split
                .end_body(function.as_ref().map(|function| function.name.as_str()));
        }
        self.function_end(function);
        // A function defined here may stand for a program of the same
        // name (`node() { NODE_OPTIONS=… command node "$@"; }`) from
        // here on.
        self.split
            .program_env
            .note_assigned_earlier(node.kind() == node_kinds::FUNCTION_DEFINITION);
        self.split.depth.leave_repeats(usize::from(body));
        self.split.depth.leave_bodies(usize::from(body));
        self.split.depth.leave_always_taken(usize::from(taken));
        self.split.depth.leave_branches(1);
    }

    /// Note what the words of a `for` or a `case` at `node` change for what
    /// follows. Words the grammar cut make the line read two ways. A loop
    /// variable may hide files, and a qualifier may let a wildcard match
    /// hidden names.
    fn note_loop_words(&mut self, node: Node<'_>) {
        if matches!(
            node.kind(),
            node_kinds::FOR_STATEMENT | node_kinds::CASE_STATEMENT
        ) && self.cut_children(node)
        {
            self.split.read_as_two(Some(node.kind()));
        }
        if node.kind() == node_kinds::FOR_STATEMENT
            && node
                .child_by_field_name("variable")
                .is_some_and(|name| unit::text(&name, self.source) == dotglob::GLOBIGNORE)
        {
            self.split.options.hide();
        }
        // `for f in *git(D); do rm -rf "$f"; done`: the body works
        // on names the qualifier let a wildcard match.
        let mut cursor = node.walk();
        if node.kind() == node_kinds::FOR_STATEMENT
            && node
                .children_by_field_name("value", &mut cursor)
                .any(|word| self.qualified(word))
        {
            self.split.options.hide_functions();
        }
    }

    /// A test, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn test_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut hidden = false;
        let mut assigns = false;
        unit::for_each_node(node, |inner| {
            hidden |= inner.kind() == node_kinds::RAW_STRING && {
                let text = unit::text(&inner, self.source);
                text.contains("$(") || text.contains('`')
            };
            assigns |= assigns_in_test(inner, self.source);
        });
        if hidden {
            self.split.problem(
                Rule::Unknown,
                "may run a command hidden in a test's arithmetic",
                Some(unit::text(&node, self.source)),
            );
        }
        if assigns {
            self.split.problem(
                Rule::Unknown,
                "may set a variable in a test's arithmetic",
                Some(unit::text(&node, self.source)),
            );
        }
        self.children(node, stage, level);
    }

    /// A subshell or a substitution, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    pub(super) fn apart_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.substituted(node);
        let saved = self.save_apart();
        self.split.depth.enter_subshells(1);
        self.children(node, stage, level);
        self.split.depth.leave_subshells(1);
        self.restore_apart(saved);
    }

    /// What [`Self::apart_node`] puts back after its children, held on the
    /// heap so that the frame of the walk, which nests as deep as the tree,
    /// does not hold it.
    #[inline(never)]
    pub(super) fn save_apart(&mut self) -> Box<(unit::SavedLocation, unit::Hidden)> {
        Box::new((
            self.split.dir_snapshot(),
            self.split.options.hidden_snapshot(),
        ))
    }

    #[inline(never)]
    #[allow(
        clippy::boxed_local,
        reason = "the box keeps the saved state off the frame of the walk that recurses"
    )]
    pub(super) fn restore_apart(&mut self, saved: Box<(unit::SavedLocation, unit::Hidden)>) {
        let (outer, hidden) = *saved;
        self.split.restore_dir(outer);
        self.split.options.restore_hidden(hidden);
    }
}
