//! What a method call on a value does.

use tree_sitter::Node;

use crate::act_sink::ActSink;
use crate::{named_path, Act};

use super::args::JavaScriptArgs;
use super::call_kinds::DISTINCT;
use super::node_kinds;
use super::tables::{GLOBAL_FUNCTIONS, METHODS_OF_TEXT, NAMES_ONLY};
use super::JavaScriptReader;

impl JavaScriptReader<'_> {
    /// Reads a call the reader does not know.
    ///
    /// Some methods only the file system, `child_process` and the like have
    /// (`rmSync`, `execSync`). Such a method, on an object the reader cannot
    /// name, is a delete, a write or a command it cannot follow, so it is code
    /// not read.
    /// Otherwise it is a method called on a file made by `Bun.file(path)`.
    pub(super) fn method(&mut self, function: Node<'_>, name: Option<&str>, call: Node<'_>) {
        let property = match function.kind() {
            node_kinds::MEMBER_EXPRESSION => function
                .child_by_field_name("property")
                .map(|property| self.text(property).to_string()),
            node_kinds::SUBSCRIPT_EXPRESSION => function
                .child_by_field_name("index")
                .and_then(|index| self.literal(index)),
            _ => None,
        };
        // The name an alias stands for counts too (`const r = x.rmSync`).
        let last = name.and_then(|name| name.rsplit('.').next());
        if property
            .as_deref()
            .into_iter()
            .chain(last)
            .any(|name| DISTINCT.contains(&name))
        {
            self.reading.unread(self.text(call));
            return;
        }
        if function.kind() != node_kinds::MEMBER_EXPRESSION {
            return;
        }
        let (Some(receiver), Some(property)) = (
            function.child_by_field_name("object"),
            function.child_by_field_name("property"),
        ) else {
            return;
        };
        let method = self.text(property);
        if !matches!(method, "delete" | "unlink" | "write" | "writer") {
            return;
        }
        let Some(file) = self.constructed(receiver, "Bun.file") else {
            return;
        };
        let target = self.target(&file, 0);
        self.act(target.map(|target| {
            if matches!(method, "delete" | "unlink") {
                Act::Remove(target)
            } else {
                Act::Write(target)
            }
        }));
    }

    /// Notes a call the reader has no row for.
    ///
    /// It is not a delete, a write, a read or a command it follows. A `new`
    /// counts too. It may read, write or delete a file, or run anything, so it
    /// is code not read ([`Act::Unread`]). The exception is a call on an
    /// explicit list of calls that touch nothing ([`Self::touches_nothing`]).
    /// When it is given a path, as a string or built from the home directory,
    /// it is an [`Act::Opaque`] of that path instead. A caller judges such a
    /// path as `cat PATH` when it is a key.
    pub(super) fn unmodeled(
        &mut self,
        function: Node<'_>,
        name: Option<&str>,
        args: &JavaScriptArgs<'_>,
        call: Node<'_>,
    ) {
        if self.touches_nothing(function, name) {
            return;
        }
        let mut given = Vec::new();
        for node in &args.positional {
            let mut cursor = node.walk();
            match node.kind() {
                node_kinds::ARRAY => given.extend(node.named_children(&mut cursor)),
                node_kinds::OBJECT => given.extend(
                    node.named_children(&mut cursor)
                        .filter_map(|pair| pair.child_by_field_name("value")),
                ),
                _ => given.push(*node),
            }
        }
        let before = self.reading.acts.len();
        for node in given {
            if let Some(path) = self.value(node, 0).as_deref().and_then(named_path) {
                self.reading.acts.push(Act::Opaque(path));
            }
        }
        if self.reading.acts.len() == before {
            self.reading.unread(self.text(call));
        }
    }

    /// Whether a call the reader has no row for touches nothing.
    ///
    /// Such a call is one of these:
    /// - a global function or class that only computes (`String`, `parseInt`,
    ///   `Map`);
    /// - a function or class the code defines, whose own calls are read where
    ///   they are written;
    /// - a function of a module that only looks at names or computes
    ///   (`path`, `JSON`, `Object`, `console`);
    /// - a method of a string, an array, a map, a promise or a stream, on a
    ///   value of the code's own.
    ///
    /// Anything else is not. That includes a function of any other module, one
    /// a name bound from a module stands for, a method it has no row for, and
    /// a call of a call.
    pub(super) fn touches_nothing(&mut self, function: Node<'_>, name: Option<&str>) -> bool {
        let mut function = function;
        // `(function () {…})()`, `(x => …)()`.
        while function.kind() == node_kinds::PARENTHESIZED_EXPRESSION {
            let Some(inner) = function.named_child(0) else {
                return false;
            };
            function = inner;
        }
        match function.kind() {
            // A function written where it is called: its body is read there.
            // `super(…)` and `import(…)` are read where they are.
            node_kinds::ARROW_FUNCTION
            | node_kinds::FUNCTION_EXPRESSION
            | node_kinds::GENERATOR_FUNCTION
            | node_kinds::CLASS
            | node_kinds::SUPER
            | node_kinds::IMPORT => true,
            node_kinds::IDENTIFIER => {
                let text = self.text(function);
                match self.cache.aliases.get(text) {
                    Some(resolved) => Self::names_only(resolved),
                    None => GLOBAL_FUNCTIONS.contains(&text) || self.callables.contains(text),
                }
            }
            node_kinds::MEMBER_EXPRESSION => {
                let Some(property) = function.child_by_field_name("property") else {
                    return false;
                };
                let method = self.text(property);
                if let Some(name) = name {
                    // A chain of names: of a module, an import or a name
                    // nothing here bound, or of a value of the code's own.
                    let mut root = function;
                    while let Some(object) = root
                        .child_by_field_name("object")
                        .filter(|_| root.kind() == node_kinds::MEMBER_EXPRESSION)
                    {
                        root = object;
                    }
                    let module = match root.kind() {
                        node_kinds::IDENTIFIER => {
                            let root = self.text(root);
                            self.cache.aliases.contains_key(root) || !self.bound.contains(root)
                        }
                        node_kinds::THIS => false,
                        _ => true,
                    };
                    if module {
                        return Self::names_only(name);
                    }
                }
                METHODS_OF_TEXT.contains(&method) || self.methods.contains(method)
            }
            _ => false,
        }
    }

    /// Whether a call of the dotted name `name` only looks at names or
    /// computes.
    ///
    /// It is one of the functions of a module that do only that.
    pub(super) fn names_only(name: &str) -> bool {
        NAMES_ONLY.iter().any(|start| name.starts_with(start))
    }
}
