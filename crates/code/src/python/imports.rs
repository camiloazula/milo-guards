//! The names Python `import` binds, and how the reader follows them.

use tree_sitter::Node;

use crate::parse_budget::Parsed;
use crate::{parse_budget, walk, Act, Language};

use super::call_kinds::{kind, module_named, rebase, PATHS};
use super::node_kinds;
use super::tables::{fresh, HOLDERS};
use super::{parse, translate_newlines, Reader};

impl<'s> Reader<'s> {
    pub(super) fn text(&self, node: Node<'_>) -> &'s str {
        parse_budget::text(&node, self.src)
    }

    /// What a name stands for in this code: what `import` bound it to, or
    /// itself.
    pub(super) fn resolve(&self, name: &str) -> String {
        self.cache
            .aliases
            .get(name)
            .map_or_else(|| fresh(name), |value| rebase(value))
    }

    /// Whether literal code that `exec`, `eval` or a profiler runs shares names
    /// with this code, in a way the reader would not see.
    ///
    /// The code runs in this code's namespace. So a name it binds is a name
    /// here (`exec("import shutil as j")`, then `j.rmtree(…)`). And a name this
    /// code bound is one there (`import shutil as s`, then
    /// `exec("s.rmtree(…)")` ). The nested code is read apart, from a table of
    /// its own. It may bind a name to something the reader follows, other than
    /// what the name stands for here. Or it may use a name bound here to such
    /// a thing. Either way the line is not read. The same is asked of the code
    /// inside the nested code, at any depth. Past the depth that can be read,
    /// the answer is yes.
    pub(super) fn shares_names(&mut self, text: &str) -> bool {
        if self.nesting >= parse_budget::MAX_DEPTH {
            return true;
        }
        let translated = translate_newlines(text);
        let tree = match parse(self.budget, &translated) {
            Parsed::Tree(tree) => tree,
            // Code not read may share any name.
            Parsed::Stopped => return true,
            // Code that does not parse raises before it runs a thing.
            Parsed::Error | Parsed::Failed => return false,
        };
        let root = tree.root_node();
        let mut inner = Reader::new(
            &translated,
            self.budget,
            self.cache.aliases.clone(),
            self.modules.clone(),
            self.nesting + 1,
        );
        inner.collect_imports(root);
        // A name bound again to something else the reader follows is one
        // `bind` has already marked unread in the inner reading.
        let mut shares =
            inner.reading.deep
                || !inner.reading.acts.is_empty()
                || inner.cache.aliases.iter().any(|(name, value)| {
                    rebase(value) != self.resolve(name) && inner.followed(value)
                });
        walk(self.budget, root, |node, field, _| {
            if node.kind() == node_kinds::IDENTIFIER && field != Some("attribute") {
                let name = self.text_of(node, &translated);
                if let Some(value) = self.cache.aliases.get(name) {
                    shares |= self.resolve(name) != fresh(name) && self.followed(value);
                }
            }
            !shares
        });
        if !shares {
            inner.walk_all(root);
            shares = inner.shared;
        }
        shares
    }

    /// The text of `node` in `src`, which is not the code this reader holds.
    pub(super) fn text_of<'a>(&self, node: Node<'_>, src: &'a str) -> &'a str {
        parse_budget::text(&node, src)
    }

    /// Note literal code `exec`, `eval` or a profiler runs, which `call` is
    /// the call of: when it shares names with this code, the line is unread.
    pub(super) fn literal_code(&mut self, text: String, call: Node<'_>) {
        if self.shares_names(&text) {
            self.shared = true;
            self.reading.unread(self.text(call));
        }
        self.reading.acts.push(Act::Code(Language::Python, text));
    }

    pub(super) fn collect_imports(&mut self, root: Node<'_>) {
        let mut found = Vec::new();
        parse_budget::for_each_node(self.budget, root, |node| match node.kind() {
            node_kinds::IMPORT_STATEMENT
            | node_kinds::IMPORT_FROM_STATEMENT
            | node_kinds::ASSIGNMENT
            | node_kinds::NAMED_EXPRESSION => {
                found.push(node);
            }
            _ => {}
        });
        for node in found {
            // `o = os`, `m = __import__('os')`: a name for a module or call;
            // also `(o := os)`.
            if matches!(
                node.kind(),
                node_kinds::ASSIGNMENT | node_kinds::NAMED_EXPRESSION
            ) {
                self.bind_assigned(node);
                continue;
            }
            if node.kind() == node_kinds::IMPORT_STATEMENT {
                self.bind_imported(node);
                continue;
            }
            self.bind_imported_from(node);
        }
    }

    /// Bind the name an assignment or a walrus gives a module or a call.
    fn bind_assigned(&mut self, node: Node<'_>) {
        let (left, right) = if node.kind() == node_kinds::ASSIGNMENT {
            (
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            )
        } else {
            (
                node.child_by_field_name("name"),
                node.child_by_field_name("value"),
            )
        };
        if let (Some(left), Some(right)) = (left, right) {
            if left.kind() == node_kinds::IDENTIFIER {
                if let Some(name) = self.qualified(right, 0) {
                    self.bind(self.text(left), name, node);
                }
            }
        }
    }

    /// Bind the names an `import` statement gives its modules.
    fn bind_imported(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        for name in node.children_by_field_name("name", &mut cursor) {
            if name.kind() == node_kinds::ALIASED_IMPORT {
                if let (Some(real), Some(alias)) = (
                    name.child_by_field_name("name"),
                    name.child_by_field_name("alias"),
                ) {
                    self.bind(self.text(alias), self.text(real).to_string(), node);
                    self.modules.insert(self.text(real).to_string());
                }
            } else {
                // `import a.b.c` binds `a`.
                let text = self.text(name);
                let first = text.split('.').next().unwrap_or(text);
                self.bind(first, first.to_string(), node);
                self.modules.insert(first.to_string());
            }
        }
    }

    /// Bind the names a `from … import` statement gives what it imports.
    fn bind_imported_from(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let Some(module) = node.child_by_field_name("module_name") else {
            return;
        };
        let module = self.text(module).to_string();
        if node
            .children(&mut cursor)
            .any(|child| child.kind() == node_kinds::WILDCARD_IMPORT)
        {
            self.star_import(&module);
        }
        let mut cursor = node.walk();
        for name in node.children_by_field_name("name", &mut cursor) {
            let (real, alias) = if name.kind() == node_kinds::ALIASED_IMPORT {
                (
                    name.child_by_field_name("name"),
                    name.child_by_field_name("alias"),
                )
            } else {
                (Some(name), Some(name))
            };
            if let (Some(real), Some(alias)) = (real, alias) {
                self.bind(
                    self.text(alias),
                    format!("{module}.{}", self.text(real)),
                    node,
                );
            }
        }
    }

    /// Record that `name` stands for `value`. A name is one thing in the
    /// reader's table wherever and however often it is written. A name may be
    /// bound again to something else (`import os`, then `if 0: import json as
    /// os`; a binding in a function that is never called). When either of the
    /// two is one the reader looks for, it cannot follow the name, and the line
    /// is unread.
    pub(super) fn bind(&mut self, name: &str, value: String, at: Node<'_>) {
        if let Some(before) = self.cache.aliases.get(name) {
            if *before != value && (self.followed(before) || self.followed(&value)) {
                self.reading.unread(self.text(at));
            }
        }
        self.cache.alias(name.to_string(), value);
    }

    /// Whether `name`, a dotted name the reader found, is one it reads calls
    /// by: a call it knows, or a module or one of its members.
    pub(super) fn followed(&self, name: &str) -> bool {
        let rebased = rebase(name);
        let first = rebased.split('.').next().unwrap_or(&rebased);
        kind(&rebased).is_some()
            || module_named(first).is_some()
            || self.is_module(first)
            || self.is_module(&rebased)
            || HOLDERS.contains(&first)
            || PATHS.contains(&first)
            || rebased.starts_with("pathlib.")
    }

    /// `from os import *` makes every name in `os` a bare one.
    pub(super) fn star_import(&mut self, module: &str) {
        const MODULES: [&str; 8] = [
            "os",
            "shutil",
            "subprocess",
            "pathlib",
            "io",
            "codecs",
            "pty",
            "fileinput",
        ];
        if !MODULES.contains(&module) {
            return;
        }
        for name in [
            "remove",
            "unlink",
            "rmdir",
            "removedirs",
            "rename",
            "replace",
            "renames",
            "symlink",
            "link",
            "truncate",
            "mkdir",
            "makedirs",
            "mkfifo",
            "chmod",
            "lchmod",
            "chown",
            "lchown",
            "chdir",
            "system",
            "popen",
            "open",
            "rmtree",
            "copy",
            "copy2",
            "copyfile",
            "copytree",
            "move",
            "make_archive",
            "run",
            "call",
            "check_call",
            "check_output",
            "Popen",
            "getoutput",
            "getstatusoutput",
            "spawn",
            "execv",
            "execvp",
            "Path",
            "PurePath",
            "copymode",
            "copystat",
            "kill",
            "killpg",
            "input",
            "FileInput",
        ] {
            let qualified = format!("{module}.{name}");
            if kind(&qualified).is_some() || qualified.starts_with("pathlib.") {
                self.cache.alias(name.to_string(), qualified);
            }
        }
    }
}
