//! The walk of the compound statements: tests, arithmetic, counted and apart commands.

use tree_sitter::Node;

use super::assignments::assigns_in_test;
use super::PosixWalker;
use crate::posix::node_kinds;
use crate::unit::{Arg, Stage};
use crate::{arg::OPAQUE, unit, words::dotglob, Rule};

/// The operators of a test that look up the file after them.
const FILE_TESTS: [&str; 20] = [
    "-a", "-b", "-c", "-d", "-e", "-f", "-g", "-h", "-k", "-p", "-r", "-s", "-u", "-w", "-x", "-G",
    "-L", "-N", "-O", "-S",
];

/// The operators of a test that look up the files on both sides.
const FILE_PAIRS: [&str; 3] = ["-nt", "-ot", "-ef"];

/// Returns the operators and the words of the test `node`, in line order.
fn test_words(node: Node<'_>) -> Vec<Node<'_>> {
    let mut words = Vec::new();
    unit::for_each_node_until(node, |inner| {
        let grouped = matches!(
            inner.kind(),
            node_kinds::TEST_COMMAND
                | node_kinds::UNARY_EXPRESSION
                | node_kinds::BINARY_EXPRESSION
                | node_kinds::PARENTHESIZED_EXPRESSION
        );
        if !grouped && inner.is_named() {
            words.push(inner);
        }
        grouped
    });
    words
}

impl PosixWalker<'_> {
    /// Walks an arithmetic or test expression of two operands.
    ///
    /// It is kept out of `node`, which the walk recurses through.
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
            self.split.turn_dotglob_on();
        }
        // `((PATH=1))` sets a variable the interpreter after it may
        // be given.
        let assigned = assigns && self.in_arithmetic(node);
        self.split.note_assigned(assigned);
        if let (true, Some(left)) = (assigned, node.child_by_field_name("left")) {
            self.set_by_operand(left);
        }
        self.children(node, stage, level);
    }
}

impl PosixWalker<'_> {
    /// Walks a `${…}` expansion, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn expansion_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.assigns_ignore(node) {
            self.split.turn_dotglob_on();
        }
        let assigned = self.assigns_default(node);
        self.split.note_assigned(assigned);
        self.children(node, stage, level);
    }

    /// Walks an arithmetic operand counted up or down, or a unary expression.
    ///
    /// It is kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn counted_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let text = unit::text(&node, self.source);
        let bare = text.replace("++", "").replace("--", "");
        if bare.len() < text.len() && bare.trim() == dotglob::GLOBIGNORE {
            self.split.turn_dotglob_on();
        }
        let assigned = bare.len() < text.len() && self.in_arithmetic(node);
        self.split.note_assigned(assigned);
        if assigned {
            if let Some(operand) = node.named_child(0) {
                self.set_by_operand(operand);
            }
        }
        self.children(node, stage, level);
    }

    /// Walks a branch, a loop or a function definition.
    ///
    /// It is kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn compound_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body = !matches!(
            node.kind(),
            node_kinds::IF_STATEMENT | node_kinds::CASE_STATEMENT
        );
        self.note_loop_words(node);
        let function = self.function_start(node);
        // `if true; then …; fi` always runs its body, so a `cd` in it
        // surely runs. For everything else the body is still a branch:
        // an option it sets, a definition, and where a `cd` is placed.
        let taken = self.always_taken(node);
        // The variable of `for` and `select` is set for the body
        // (`for PATH in /x; do …`).
        self.split
            .note_assigned(node.kind() == node_kinds::FOR_STATEMENT);
        self.split.enter_branches(1);
        self.split.enter_always_taken(usize::from(taken));
        self.split.enter_bodies(usize::from(body));
        self.split.enter_repeats(usize::from(body));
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
            .note_assigned_earlier(node.kind() == node_kinds::FUNCTION_DEFINITION);
        self.split.leave_repeats(usize::from(body));
        self.split.leave_bodies(usize::from(body));
        self.split.leave_always_taken(usize::from(taken));
        self.split.leave_branches(1);
    }

    /// Notes what the words of a `for` or a `case` at `node` change.
    ///
    /// They change what follows. Words the grammar cut make the line read two
    /// ways. A loop variable may hide files, and a qualifier may let a wildcard
    /// match hidden names.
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
            self.split.turn_dotglob_on();
        }
        // `for f in *git(D); do rm -rf "$f"; done`: the body works
        // on names the qualifier let a wildcard match.
        let mut cursor = node.walk();
        if node.kind() == node_kinds::FOR_STATEMENT
            && node
                .children_by_field_name("value", &mut cursor)
                .any(|word| self.qualified(word))
        {
            self.split.turn_dotglob_on_in_functions();
        }
    }

    /// Walks a test, kept out of `node`, which the walk recurses through.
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
        self.note_tested_shares(node);
        self.children(node, stage, level);
    }

    /// Notes each word of the test `node` that looks up a file on a share.
    ///
    /// Looking it up contacts the server (`[ -f //host/share/x ]`). A share is
    /// a word that starts with two separators. So only those are kept, with a
    /// dynamic part of one read as some name.
    #[inline(never)]
    fn note_tested_shares(&mut self, node: Node<'_>) {
        let words = test_words(node);
        for (at, word) in words.iter().enumerate() {
            if word.kind() != node_kinds::TEST_OPERATOR {
                continue;
            }
            let operator = unit::text(word, self.source);
            let after = words.get(at + 1);
            let operands = if FILE_TESTS.contains(&operator) {
                [None, after]
            } else if FILE_PAIRS.contains(&operator) {
                [at.checked_sub(1).and_then(|at| words.get(at)), after]
            } else {
                continue;
            };
            for operand in operands.into_iter().flatten() {
                let text = match self.arg(*operand) {
                    Arg::Known(text) => text,
                    // A dynamic part names some server, share or file.
                    Arg::Template { text, .. } => text.replace(OPAQUE, "x"),
                    Arg::Unknown(_) | Arg::Input | Arg::Null => continue,
                };
                let mut chars = text.chars();
                let separator = |c: Option<char>| matches!(c, Some('/' | '\\'));
                if separator(chars.next()) && separator(chars.next()) {
                    self.split.note_tested(Arg::Known(text));
                }
            }
        }
    }

    /// Walks a subshell or a substitution, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    pub(super) fn apart_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.substituted(node);
        let saved = self.save_apart();
        self.split.enter_subshells(1);
        self.children(node, stage, level);
        self.split.leave_subshells(1);
        self.restore_apart(saved);
    }

    /// Returns what [`Self::apart_node`] puts back after its children, held on the
    /// heap.
    ///
    /// It is held there so that the frame of the walk, which nests as deep as
    /// the tree, does not hold it.
    #[inline(never)]
    pub(super) fn save_apart(&mut self) -> Box<(unit::SavedLocation, unit::DotglobFlags)> {
        Box::new((self.split.dir_snapshot(), self.split.dotglob_snapshot()))
    }

    #[inline(never)]
    #[allow(
        clippy::boxed_local,
        reason = "the box keeps the saved state off the frame of the walk that recurses"
    )]
    pub(super) fn restore_apart(&mut self, saved: Box<(unit::SavedLocation, unit::DotglobFlags)>) {
        let (outer, dotglob) = *saved;
        self.split.restore_dir(outer);
        self.split.restore_dotglob(dotglob);
    }
}
