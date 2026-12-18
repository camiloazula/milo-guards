//! The walk over the syntax tree and the names each node uses.

use tree_sitter::Node;

use crate::{walk, writes, Ancestor};

use super::args::PythonArgs;
use super::call_kinds::{kind, PythonCallKind, MODULES};
use super::node_kinds;
use super::tables::{DUNDERS, HOLDERS, METHODS};
use super::PythonReader;

/// Whether `mode` is a mode `open` takes.
///
/// A mode holds:
///
/// - the letters `r`, `w`, `x`, `a`, `b`, `t`, `+` and `U`, each once;
/// - one of `r`, `w`, `x` and `a`, or a `U` alone;
/// - not both `b` and `t`.
///
/// `Path.open` raises on anything else before it opens a file.
pub(super) fn is_open_mode(mode: &str) -> bool {
    let letters: Vec<char> = mode.chars().collect();
    let distinct = letters
        .iter()
        .enumerate()
        .all(|(at, letter)| !letters[..at].contains(letter));
    let base = letters
        .iter()
        .filter(|letter| matches!(letter, 'r' | 'w' | 'x' | 'a'))
        .count();
    distinct
        && letters
            .iter()
            .all(|letter| matches!(letter, 'r' | 'w' | 'x' | 'a' | 'b' | 't' | '+' | 'U'))
        && (base == 1 || (base == 0 && letters.contains(&'U')))
        && !(letters.contains(&'b') && letters.contains(&'t'))
}

/// Whether a string handed to a method called `open` opens a file for
/// writing.
///
/// It does when it is one of these:
/// - an `open` mode that writes (`w`, `a`, `x`, `+`);
/// - a `tarfile` mode (`w:gz`, `a:`);
/// - a `dbm` flag that makes a database (`c`, `n`).
pub(super) fn opens_for_writing(literal: &str) -> bool {
    (is_open_mode(literal) && writes(Some(literal)))
        || literal
            .split_once([':', '|'])
            .is_some_and(|(mode, _)| matches!(mode, "w" | "a" | "x"))
        || matches!(literal, "c" | "n")
}

/// Returns a string literal's text with its escapes read.
///
/// Python reads a string that is not raw so.
///
/// It reads `\n`, `\x41`, `é` and octal, and a backslash before anything else
/// stays. It is `None` when an escape is not decoded: `\N{NAME}`, a `\x` or
/// `\u` without its digits, a number that is no character. The string is then
/// dynamic.
pub(super) fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else {
            out.push('\\');
            break;
        };
        match next {
            '\n' => {}
            '\\' | '\'' | '"' => out.push(next),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '0'..='7' => {
                let mut digits = String::from(next);
                while digits.len() < 3 && chars.peek().is_some_and(|c| ('0'..='7').contains(c)) {
                    digits.extend(chars.next());
                }
                out.push(
                    u32::from_str_radix(&digits, 8)
                        .ok()
                        .and_then(char::from_u32)?,
                );
            }
            'x' | 'u' | 'U' => {
                let count = match next {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let digits: String = (0..count)
                    .map_while(|_| chars.next_if(char::is_ascii_hexdigit))
                    .collect();
                out.push(
                    u32::from_str_radix(&digits, 16)
                        .ok()
                        .filter(|_| digits.len() == count)
                        .and_then(char::from_u32)?,
                );
            }
            // `\N{NAME}` is a character the name stands for, which the reader
            // does not look up.
            'N' => return None,
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    Some(out)
}

impl PythonReader<'_> {
    /// Reads every node under `root`, once the names `import` bound are known.
    ///
    /// The walk stops once the code is found to nest too deeply to read: the
    /// line is unreadable whatever else is in it.
    pub(super) fn walk_all(&mut self, root: Node<'_>) {
        self.collect_constants(root);
        self.cache.forget();
        self.cache.walking = true;
        walk(self.budget, root, |node, field, above| {
            // Python reads a name in its NFKC form (`ｒｅｍｏｖｅ` is `remove`),
            // which the reader does not compute: a name that is not ASCII is
            // a name it does not follow.
            if node.kind() == node_kinds::IDENTIFIER && !self.text(node).is_ascii() {
                self.reading.unread(self.text(node));
            }
            match node.kind() {
                node_kinds::IMPORT_STATEMENT
                | node_kinds::IMPORT_FROM_STATEMENT
                | node_kinds::ASSIGNMENT => {
                    self.class_binding(node, above);
                }
                node_kinds::CALL => self.call(node, field, above),
                node_kinds::ATTRIBUTE | node_kinds::IDENTIFIER => {
                    self.reference(node, field, above);
                }
                node_kinds::SUBSCRIPT => self.subscript(node),
                node_kinds::DECORATOR => self.decorator(node),
                node_kinds::EXEC_STATEMENT => self.exec_statement(node),
                _ => {}
            }
            if matches!(
                node.kind(),
                node_kinds::ASSIGNMENT | node_kinds::AUGMENTED_ASSIGNMENT
            ) {
                self.sys_path_assignment(node);
                self.environment_assignment(node);
            }
            if matches!(
                node.kind(),
                node_kinds::ASSIGNMENT
                    | node_kinds::AUGMENTED_ASSIGNMENT
                    | node_kinds::FOR_STATEMENT
                    | node_kinds::FOR_IN_CLAUSE
                    | node_kinds::AS_PATTERN
            ) {
                self.member_assignment(node);
            }
            !self.reading.deep
        });
    }

    /// Reads a name or attribute used without being called.
    ///
    /// It is an alias of a call the reader cannot follow.
    pub(super) fn reference<'t>(
        &mut self,
        node: Node<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) {
        // A name that reaches what the reader cannot follow, called or not.
        if node.kind() == node_kinds::ATTRIBUTE
            && node
                .child_by_field_name("attribute")
                .is_some_and(|attribute| DUNDERS.contains(&self.text(attribute)))
        {
            self.reading.unread(self.text(node));
            return;
        }
        self.used(node, field, above);
    }

    /// Reads a name, attribute or call-as-name in the field `field` of the last
    /// of `above`.
    ///
    /// A call-as-name is one like `__import__('os')`. It is unread when it is a
    /// call the reader cannot follow handed on. It is also unread when it is a
    /// module put where its attributes are not looked up by name.
    pub(super) fn used<'t>(&mut self, node: Node<'t>, field: Option<&str>, above: &[Ancestor<'t>]) {
        let Some(parent) = above.last() else {
            return;
        };
        let is = |name: &str| field == Some(name);
        let skipped = match parent.node.kind() {
            node_kinds::CALL => is("function"),
            node_kinds::ATTRIBUTE => is("attribute"),
            node_kinds::KEYWORD_ARGUMENT => is("name"),
            node_kinds::FUNCTION_DEFINITION | node_kinds::CLASS_DEFINITION => is("name"),
            // A name in a parameter list is the parameter's, and what it is
            // given when none is passed (`r=os.remove`) is read.
            node_kinds::DEFAULT_PARAMETER | node_kinds::TYPED_DEFAULT_PARAMETER => is("name"),
            node_kinds::DOTTED_NAME
            | node_kinds::ALIASED_IMPORT
            | node_kinds::IMPORT_STATEMENT
            | node_kinds::IMPORT_FROM_STATEMENT
            | node_kinds::PARAMETERS
            | node_kinds::LAMBDA_PARAMETERS
            | node_kinds::TYPED_PARAMETER
            | node_kinds::GLOBAL_STATEMENT
            | node_kinds::NONLOCAL_STATEMENT
            | node_kinds::RELATIVE_IMPORT => true,
            _ => false,
        };
        if skipped {
            return;
        }
        let Some(name) = self.qualified(node, 0) else {
            return;
        };
        let unfollowable = kind(&name).is_some_and(|kind| {
            !matches!(kind, PythonCallKind::Import | PythonCallKind::Getattr)
                || node.kind() == node_kinds::IDENTIFIER
        });
        let method = node.kind() == node_kinds::ATTRIBUTE
            && node
                .child_by_field_name("attribute")
                .is_some_and(|attribute| {
                    let attribute = self.text(attribute);
                    METHODS.contains(&attribute)
                });
        if unfollowable || method || (self.is_module(&name) && self.escapes(node, field, above)) {
            self.reading.unread(self.text(node));
        }
    }

    /// Reads a decorator that is not a call (`@foo.bar`).
    ///
    /// It calls what it names with the function it decorates. The reader takes
    /// that as a call it has no row for, unless it touches nothing.
    pub(super) fn decorator(&mut self, node: Node<'_>) {
        let Some(expression) = node.named_child(0) else {
            return;
        };
        if !matches!(
            expression.kind(),
            node_kinds::IDENTIFIER | node_kinds::ATTRIBUTE
        ) {
            return;
        }
        let name = self.qualified(expression, 0);
        if name.as_deref().and_then(kind).is_some() {
            return;
        }
        let args = PythonArgs {
            positional: Vec::new(),
            keywords: Vec::new(),
            splat: false,
            splat_at: None,
            dir_fd: false,
        };
        if !self.touches_nothing(expression, name.as_deref(), &args) {
            self.reading.unread(self.text(node));
        }
    }

    /// Reads a name bound in a class body as a class attribute, not a name.
    ///
    /// An example is `class C: o = os`, then `C.o.remove(…)`. So the reader
    /// does not follow an import there, or an assignment of a module or of a
    /// call it knows.
    pub(super) fn class_binding<'t>(&mut self, node: Node<'t>, above: &[Ancestor<'t>]) {
        // The nodes above are looked through: units of the reader's work.
        if !self.budget.walk(above.len()) {
            return;
        }
        let in_class = above
            .iter()
            .rev()
            .find(|ancestor| {
                matches!(
                    ancestor.node.kind(),
                    node_kinds::CLASS_DEFINITION
                        | node_kinds::FUNCTION_DEFINITION
                        | node_kinds::LAMBDA
                )
            })
            .is_some_and(|ancestor| ancestor.node.kind() == node_kinds::CLASS_DEFINITION);
        if !in_class {
            return;
        }
        let binds = match node.kind() {
            node_kinds::ASSIGNMENT => node
                .child_by_field_name("right")
                .and_then(|right| self.qualified(right, 0))
                .is_some_and(|name| kind(&name).is_some() || self.is_module(&name)),
            _ => true,
        };
        if binds {
            self.reading.unread(self.text(node));
        }
    }

    /// Whether `name` is a module.
    ///
    /// A module's attributes reach other modules, and so the calls the reader
    /// looks for.
    pub(super) fn is_module(&self, name: &str) -> bool {
        MODULES.contains(&name) || HOLDERS.contains(&name) || self.modules.contains(name)
    }

    /// Whether a module is put where the reader loses it.
    ///
    /// The reader keeps a module in these places:
    /// - the object of an attribute (`os.remove`);
    /// - the value of a name it records (`o = os`, also in a chain);
    /// - a name being set;
    /// - a statement of its own.
    ///
    /// Anywhere else loses it. It may be handed to a call, held in a list, a
    /// dict or a loop, returned, or given as a default. Then it may come back
    /// under a name the reader does not follow (`f(os)` with `def f(o):
    /// o.remove(...)`).
    pub(super) fn escapes<'t>(
        &mut self,
        node: Node<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) -> bool {
        let mut field = field;
        let mut at = above.len();
        while let Some(parent) = at.checked_sub(1).and_then(|index| above.get(index)) {
            let is = |name: &str| field == Some(name);
            match parent.node.kind() {
                node_kinds::PARENTHESIZED_EXPRESSION => {
                    field = parent.field;
                    at -= 1;
                }
                node_kinds::ATTRIBUTE => return !is("object"),
                node_kinds::EXPRESSION_STATEMENT => return false,
                node_kinds::ASSIGNMENT => {
                    let named = parent
                        .node
                        .child_by_field_name("left")
                        .is_some_and(|left| left.kind() == node_kinds::IDENTIFIER);
                    return !(is("left") || (is("right") && named));
                }
                node_kinds::ARGUMENT_LIST => {
                    // `getattr(os, 'remove')` with a literal name is followed.
                    let first =
                        parent.node.named_child(0).map(|first| first.id()) == Some(node.id());
                    let call = at.checked_sub(2).and_then(|index| above.get(index));
                    let getattr = call
                        .filter(|call| call.node.kind() == node_kinds::CALL)
                        .and_then(|call| call.node.child_by_field_name("function"))
                        .and_then(|function| self.qualified(function, 0))
                        .as_deref()
                        .and_then(kind)
                        == Some(PythonCallKind::Getattr);
                    return !(first && getattr);
                }
                _ => return true,
            }
        }
        false
    }

    /// Reads Python 2's `exec "code"`, with or without `in globals`.
    ///
    /// A literal is code like `exec("…")`'s. Anything else is dynamic.
    pub(super) fn exec_statement(&mut self, node: Node<'_>) {
        let code = node.child_by_field_name("code");
        let text = code
            .filter(|code| code.kind() == node_kinds::STRING)
            .and_then(|code| self.value(code, 0));
        match text {
            Some(text) => self.literal_code(text, node),
            None => self.reading.unread(self.text(node)),
        }
    }

    /// Reads a subscript, which may look up a name by a key it cannot follow.
    ///
    /// Examples are `sys.modules['os']` and `os.__dict__['remove']`.
    pub(super) fn subscript(&mut self, node: Node<'_>) {
        let Some(object) = node.child_by_field_name("value") else {
            return;
        };
        let name = self.qualified(object, 0);
        let lookup = name.as_deref().is_some_and(|name| {
            matches!(name, "sys.modules" | "os.environ.__dict__")
                || name.ends_with(".__dict__")
                || name.ends_with(".__globals__")
                || name == "__builtins__"
        });
        if lookup {
            self.reading.unread(self.text(node));
        }
    }
}
