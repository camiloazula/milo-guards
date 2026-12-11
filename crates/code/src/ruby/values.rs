//! The path and text values of Ruby expressions, as far as they are known.

use tree_sitter::Node;

use crate::unit::{Arg, MAX_TREE_DEPTH};
use crate::{environment, path, read_path, Parts};

use super::strings::{arguments, closing, unescape, unescape_single, Escape};
use super::tables::MAX_PATH_CHAIN;
use super::Reader;

impl Reader<'_, '_> {
    /// The path a `Pathname` value names: `Pathname.new(p)`, `Pathname(p)`,
    /// and one joined to it (`/`, `+`, `join`).
    pub(super) fn pathname(&mut self, node: Node<'_>, depth: usize) -> Option<Parts> {
        // A longer chain is a path the reader does not work out.
        if depth > MAX_PATH_CHAIN {
            return Some(Parts::unknown());
        }
        if !self.budget.walk(1) {
            return Some(Parts::unknown());
        }
        match node.kind() {
            "call" => {
                let method = node.child_by_field_name("method")?;
                let name = self.text(method);
                let receiver = node.child_by_field_name("receiver");
                let args = arguments(node);
                let constant = receiver
                    .filter(|receiver| matches!(receiver.kind(), "constant" | "scope_resolution"))
                    .map(|receiver| self.text(receiver).trim_start_matches("::"));
                match (constant, name) {
                    (Some("Pathname"), "new") | (None, "Pathname")
                        if constant.is_some() || receiver.is_none() =>
                    {
                        Some(
                            args.first()
                                .map_or_else(Parts::unknown, |first| self.parts(*first, 1)),
                        )
                    }
                    (_, "join") if receiver.is_some() => {
                        let base = self.pathname(receiver?, depth + 1)?;
                        Some(self.joined(base, &args))
                    }
                    _ => None,
                }
            }
            "binary" => {
                let operator = node.child_by_field_name("operator")?;
                if !matches!(self.text(operator), "/" | "+") {
                    return None;
                }
                let base = self.pathname(node.child_by_field_name("left")?, depth + 1)?;
                let right = node.child_by_field_name("right")?;
                Some(self.joined(base, &[right]))
            }
            "parenthesized_statements" if node.named_child_count() == 1 => {
                self.pathname(node.named_child(0)?, depth + 1)
            }
            _ => None,
        }
    }

    /// `base` with each of `nodes` joined to it as `Pathname#join` joins: an
    /// absolute part stands alone.
    pub(super) fn joined(&mut self, base: Parts, nodes: &[Node<'_>]) -> Parts {
        let mut joined = base;
        for node in nodes {
            if !joined.whole {
                return joined;
            }
            let next = self.parts(*node, 1);
            let text = crate::join(&joined.text, &next.text);
            joined = Parts {
                text,
                whole: next.whole,
            };
        }
        joined
    }

    /// What `node` is as a string, as far as the reader knows it. However
    /// the evaluation goes back into itself (a `#{…}`, a join, a call), it
    /// goes no deeper than [`MAX_TREE_DEPTH`], so no code overflows the
    /// stack.
    pub(super) fn parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        if level > MAX_TREE_DEPTH || self.nesting > MAX_TREE_DEPTH || !self.budget.walk(1) {
            return Parts::unknown();
        }
        self.nesting += 1;
        let parts = self.parts_of(node, level);
        self.nesting -= 1;
        parts
    }

    pub(super) fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts {
        match node.kind() {
            "string" => self.literal(node, level),
            "chained_string" => {
                let mut cursor = node.walk();
                let pieces: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let mut joined = Parts::whole(String::new());
                for piece in pieces {
                    let next = self.parts(piece, level + 1);
                    joined.text.push_str(&next.text);
                    if !next.whole {
                        joined.whole = false;
                        break;
                    }
                }
                joined
            }
            "parenthesized_statements" if node.named_child_count() == 1 => node
                .named_child(0)
                .map_or_else(Parts::unknown, |inner| self.parts(inner, level + 1)),
            "binary" => {
                let (Some(left), Some(operator), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("operator"),
                    node.child_by_field_name("right"),
                ) else {
                    return Parts::unknown();
                };
                if let Some(path) = self.pathname(node, 0) {
                    return path;
                }
                if self.text(operator) != "+" {
                    return Parts::unknown();
                }
                let mut joined = self.parts(left, level + 1);
                if !joined.whole {
                    return joined;
                }
                let next = self.parts(right, level + 1);
                joined.text.push_str(&next.text);
                joined.whole = next.whole;
                joined
            }
            "element_reference" => self
                .environment(node)
                .map_or_else(Parts::unknown, Parts::whole),
            "call" => self.parts_of_call(node, level),
            _ => Parts::unknown(),
        }
    }

    /// The directory `ENV["HOME"]` and the like name.
    pub(super) fn environment(&mut self, node: Node<'_>) -> Option<String> {
        let object = node.child_by_field_name("object")?;
        if self.text(object).trim_start_matches("::") != "ENV" || node.named_child_count() != 2 {
            return None;
        }
        let key = node.named_child(1)?;
        let name = self.parts(key, 1).value()?;
        environment(&name)
    }

    /// What a call gives as a string, where it is one the reader knows.
    pub(super) fn parts_of_call(&mut self, call: Node<'_>, level: usize) -> Parts {
        let Some(method) = call.child_by_field_name("method") else {
            return Parts::unknown();
        };
        let name = self.text(method).to_string();
        let args = arguments(call);
        if let Some(path) = self.pathname(call, 0) {
            return path;
        }
        let receiver = call.child_by_field_name("receiver");
        let constant = receiver
            .filter(|receiver| matches!(receiver.kind(), "constant" | "scope_resolution"))
            .map(|receiver| self.text(receiver).trim_start_matches("::"));
        match (constant, name.as_str()) {
            (Some("Dir"), "home") if args.is_empty() => Parts::whole("~".to_string()),
            (Some("Dir"), "pwd" | "getwd") => Parts::whole(".".to_string()),
            (Some("Dir"), "tmpdir") => Parts::whole("/tmp".to_string()),
            (Some("ENV"), "fetch") => {
                let name = args
                    .first()
                    .and_then(|first| self.parts(*first, level + 1).value());
                name.as_deref()
                    .and_then(environment)
                    .map_or_else(Parts::unknown, Parts::whole)
            }
            (Some("File"), "join") => {
                let mut joined = Parts::whole(String::new());
                for (at, arg) in args.iter().enumerate() {
                    let next = self.parts(*arg, level + 1);
                    if at > 0 && !joined.text.ends_with('/') && !next.text.starts_with('/') {
                        joined.text.push('/');
                    }
                    joined.text.push_str(
                        next.text.trim_start_matches(|c| {
                            c == '/' && at > 0 && joined.text.ends_with('/')
                        }),
                    );
                    if !next.whole {
                        joined.whole = false;
                        break;
                    }
                }
                joined
            }
            (Some("File"), "expand_path" | "absolute_path") => {
                let Some(first) = args.first() else {
                    return Parts::unknown();
                };
                let path = self.parts(*first, level + 1);
                match args.get(1) {
                    Some(dir) if path.whole && !path.text.starts_with(['/', '~']) => {
                        let base = self.parts(*dir, level + 1);
                        self.joined(base, &[*first])
                    }
                    _ => path,
                }
            }
            (Some(_), _) => Parts::unknown(),
            (None, "to_s" | "to_str" | "to_path" | "freeze" | "dup") if receiver.is_some() => {
                receiver.map_or_else(Parts::unknown, |receiver| self.parts(receiver, level + 1))
            }
            _ => Parts::unknown(),
        }
    }

    /// A literal string, or a command string (`` `…` ``, `%x(…)`), as the
    /// reader knows it: its text up to the first `#{…}` only known when it
    /// runs.
    pub(super) fn literal(&mut self, node: Node<'_>, level: usize) -> Parts {
        let opening = node.child(0).map_or("", |open| self.text(open));
        let single = opening == "'" || opening.starts_with("%q");
        let mut text = String::new();
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for child in children {
            match child.kind() {
                "string_content" => {
                    let content = self.text(child);
                    if single {
                        let open = opening.chars().last().unwrap_or('\'');
                        text.push_str(&unescape_single(content, open, closing(open)));
                    } else {
                        text.push_str(content);
                    }
                }
                "escape_sequence" => match unescape(self.text(child)) {
                    Some(Escape::Char(c)) => text.push(c),
                    // A backslash before a line's end is dropped with it.
                    Some(Escape::Dropped) => {}
                    None => return Parts::partial(text),
                },
                "interpolation" => {
                    let mut inner = child.walk();
                    let expressions: Vec<Node<'_>> = child.named_children(&mut inner).collect();
                    let [expression] = expressions.as_slice() else {
                        return Parts::partial(text);
                    };
                    let part = self.parts(*expression, level + 1);
                    text.push_str(&part.text);
                    if !part.whole {
                        return Parts::partial(text);
                    }
                }
                _ => return Parts::partial(text),
            }
        }
        Parts::whole(text)
    }

    /// The path `node` names, as a delete or a write takes it.
    pub(super) fn arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        path(parts.value(), self.text(node))
    }

    /// The path `node` names, as a read takes it: a folder when only its
    /// start is known.
    pub(super) fn read_arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        read_path(parts, self.text(node))
    }

    /// Each path `node` names: the elements of an array (`%w[a b]` too), or
    /// the one path.
    pub(super) fn args(&mut self, node: Node<'_>, read: bool) -> Vec<Arg> {
        if node.kind() == "string_array" {
            let mut cursor = node.walk();
            let words: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
            return words
                .into_iter()
                .map(|word| {
                    let mut inner = word.walk();
                    let plain = word
                        .named_children(&mut inner)
                        .all(|part| part.kind() == "string_content");
                    let text = self.text(word);
                    if plain && !text.contains('\\') {
                        Arg::Known(text.to_string())
                    } else {
                        Arg::Unknown(crate::shorten(text))
                    }
                })
                .collect();
        }
        if node.kind() == "array" {
            let mut cursor = node.walk();
            let elements: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
            return elements
                .into_iter()
                .map(|element| self.path_of(element, read))
                .collect();
        }
        vec![self.path_of(node, read)]
    }

    pub(super) fn path_of(&mut self, node: Node<'_>, read: bool) -> Arg {
        if node.kind() == "splat_argument" {
            return Arg::Unknown(crate::shorten(self.text(node)));
        }
        if read {
            self.read_arg(node)
        } else {
            self.arg(node)
        }
    }
}
