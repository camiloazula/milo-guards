//! The walk of the declaration builtins and of `unset`.
//!
//! It notes what they define, forget or leave unread.

use tree_sitter::Node;

use super::assignments::{
    declaration_fails, declared_name, effects_of_declaration, plain_name, Declared,
};
use super::PosixWalker;
use crate::posix::node_kinds;
use crate::programs::zip_env_options::Names;
use crate::unit::{Arg, Certainty, Stage};
use crate::words::brace_expansion::BraceSpelling;
use crate::words::dotglob::DotglobOption;
use crate::{shell_startup, unit, words::brace_expansion, words::dotglob};

impl PosixWalker<'_> {
    /// Reads `unset`, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    pub(super) fn unset_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.note_assignment();
        let mut cursor = node.walk();
        let names: Vec<&str> = node
            .named_children(&mut cursor)
            .map(|name| unit::text(&name, self.source))
            .collect();
        let function = names
            .iter()
            .any(|name| name.starts_with('-') && !name.starts_with("--") && name.contains('f'));
        if !function && names.contains(&dotglob::GLOBIGNORE) {
            self.split
                .turn_dotglob_off(DotglobOption::Bash, stage.is_none());
        }
        if !function {
            self.forget_unset(node);
        }
        self.children(node, stage, level);
    }

    /// Forgets the variables `unset` takes out (see [`Self::forget`]).
    pub(super) fn forget_unset(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let names: Vec<Arg> = node
            .named_children(&mut cursor)
            .filter(|word| !unit::text(word, self.source).starts_with('-'))
            .map(|word| self.arg(word))
            .collect();
        for name in names.iter().filter_map(declared_name) {
            self.forget(name.0.as_deref());
        }
    }

    /// Reads `export`, `declare` and their kind, kept out of `node`.
    ///
    /// The walk recurses through `node`.
    #[inline(never)]
    pub(super) fn declaration_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // What it gives a variable is not surely what the variable holds
        // when the declaration may fail (see [`declaration_fails`]).
        let fails = self.declaration_may_fail(node);
        let effects = self.declaration_effects(node);
        // What an attribute does to a value counts for the assignments of
        // the declaration that gives it, and what comes after.
        self.declares_before(&effects);
        self.with_failing(usize::from(fails), |walker| {
            walker.declaration_read(node, stage, level);
        });
        self.declares_after(&effects);
    }

    /// Returns what the declaration `node` does to the variables it names (see
    /// [`effects_of_declaration`]).
    pub(super) fn declaration_effects(&self, node: Node<'_>) -> Declared {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return Declared::default();
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                node_kinds::VARIABLE_ASSIGNMENT => {
                    Arg::Unknown(unit::text(&child, self.source).to_string())
                }
                _ => self.arg(child),
            })
            .collect();
        effects_of_declaration(unit::text(&keyword, self.source), &words)
    }

    /// Notes what a declaration does to the variables it names, before it is
    /// read.
    ///
    /// It notes the attributes that change the values it gives.
    pub(super) fn declares_before(&mut self, effects: &Declared) {
        if effects.attributes.is_some() {
            for name in &effects.names {
                self.split
                    .lock_variable(name.as_deref(), effects.attributes);
            }
        }
    }

    /// Notes what a declaration does to the variables it names, once it is
    /// read.
    ///
    /// It notes what makes the assignments after it fail. It also notes what
    /// takes the variable out of what programs are given (`export -n` of
    /// `ZIPOPT` leaves `ZIP` to read).
    pub(super) fn declares_after(&mut self, effects: &Declared) {
        for target in &effects.references {
            self.refer(target.as_deref());
        }
        if effects.locks || effects.unexports {
            for name in &effects.names {
                self.split.lock_variable(name.as_deref(), None);
            }
        }
        if effects.unexports {
            for name in &effects.names {
                self.forget(name.as_deref());
            }
        }
    }

    /// Notes the value `value` that an assignment gives the nameref `name`.
    ///
    /// A plain name makes it another name for that variable, as `declare -n
    /// NAME=target` does (see [`Self::refer`]).
    pub(super) fn reference_assigned(&mut self, name: &str, value: &Arg) {
        let name = name.split('[').next().unwrap_or(name);
        if !self.split.is_nameref(name) {
            return;
        }
        // A value that is no name (`R=-m`) is assigned to what `R` stands for,
        // which is known. A dynamic one may be a name.
        match value.known() {
            Some(text) => {
                if let Some(target) = plain_name(text) {
                    self.refer(Some(&target));
                }
            }
            None => self.refer(None),
        }
    }

    /// Notes a variable `declare -n` makes another name stand for.
    ///
    /// It is assigned through the name, which the guard does not follow. So
    /// what it holds is one more dynamic value. The `target` is `None` for a
    /// dynamic variable.
    pub(super) fn refer(&mut self, target: Option<&str>) {
        match target {
            None => self.forget(None),
            Some(name) if !shell_startup::named_file(name) => {
                let value = Arg::Unknown(format!("{name} through a reference"));
                self.with_branches(1, |walker| {
                    walker
                        .split
                        .note_variable(name, value, Names::Exact, walker.depth);
                });
            }
            Some(_) => {}
        }
    }

    /// Takes the variable out, as `unset` and `export -n` do (see
    /// `Split::forget_variable`).
    pub(super) fn forget(&mut self, name: Option<&str>) {
        self.split.forget_variable(name, Certainty::Unsure);
    }

    /// Whether the declaration `node` may fail (see [`declaration_fails`]).
    pub(super) fn declaration_may_fail(&self, node: Node<'_>) -> bool {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return false;
        };
        let mut cursor = node.walk();
        let words = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                node_kinds::VARIABLE_ASSIGNMENT => {
                    Arg::Unknown(unit::text(&child, self.source).to_string())
                }
                _ => self.arg(child),
            });
        // Only the words up to the first name are read.
        let mut options = Vec::new();
        for word in words {
            let name = word
                .known()
                .is_none_or(|text| !text.starts_with(['-', '+']))
                || matches!(word.known(), Some("--"));
            options.push(word);
            if name {
                break;
            }
        }
        declaration_fails(unit::text(&keyword, self.source), &options)
    }

    /// Reads the declaration for [`Self::declaration_node`].
    pub(super) fn declaration_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.cut_children(node) {
            self.split.read_as_two(Some(node.kind()));
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != node_kinds::VARIABLE_ASSIGNMENT && self.arg_turns_dotglob_on(child) {
                self.split.turn_dotglob_on();
            }
            if child.kind() != node_kinds::VARIABLE_ASSIGNMENT {
                self.exported_options(child);
                let text = unit::text(&child, self.source);
                // What the declaration is given is taken as written: a brace
                // list in it makes words the guard does not read for what it
                // sets.
                if brace_expansion::spell(text, self.split) != BraceSpelling::Plain {
                    self.split.unspelled(Some(text));
                }
                let written = shell_startup::AssignmentForm {
                    expanded: text.contains(['$', '`']),
                    pwd: text.contains("PWD"),
                };
                self.startup_words(&[self.arg(child)], written);
            }
        }
        let first = self.split.next_unit();
        self.declaration(node, stage);
        let own = first..self.split.next_unit();
        self.children(node, stage, level);
        // What its substitutions run is handed to it, as to a
        // command: `export $(cat .env)` sets what `cat` prints.
        self.split
            .nest(own.clone(), own.end..self.split.next_unit());
    }
}

impl PosixWalker<'_> {
    /// Sets the variable `operand` to a dynamic value.
    ///
    /// The `operand` is the left side of an arithmetic assignment, or the
    /// operand of one that counts. One spelled with an expansion may be any
    /// variable.
    pub(super) fn set_by_operand(&mut self, operand: Node<'_>) {
        let text = unit::text(&operand, self.source).trim();
        let name = if text.contains(['$', '`']) {
            Arg::Unknown(text.to_string())
        } else {
            Arg::Known(text.to_string())
        };
        self.set_by_reading(&name, Arg::Unknown(text.to_string()));
    }
}
