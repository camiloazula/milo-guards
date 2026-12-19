//! The walk over the syntax tree and the receiver of each call.

use tree_sitter::Node;

use crate::ruby_perl_shared::ScriptReader;
use crate::{parse_budget, path, Act, Language};

use super::node_kinds;
use super::strings::arguments;
use super::tables::MAX_FETCH_ROUNDS;
use super::{Receiver, RubyReader};

impl RubyReader<'_, '_> {
    /// Notes what the walk needs ahead of it.
    ///
    /// It notes the names set to a fetch from the network, and an `include
    /// FileUtils`.
    pub(super) fn prepare(&mut self, root: Node<'_>) {
        let mut fetching = Vec::new();
        let mut includes = false;
        parse_budget::for_each_node(self.budget, root, |node| match node.kind() {
            node_kinds::ASSIGNMENT => {
                if let (Some(left), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) {
                    if left.kind() == node_kinds::IDENTIFIER {
                        fetching.push((left, right));
                    }
                }
            }
            node_kinds::CALL => {
                let name = node
                    .child_by_field_name("method")
                    .map_or("", |method| parse_budget::text(&method, self.src));
                if node.child_by_field_name("receiver").is_none()
                    && matches!(name, "include" | "extend")
                    && arguments(node).iter().any(|argument| {
                        parse_budget::text(argument, self.src).ends_with("FileUtils")
                    })
                {
                    includes = true;
                }
            }
            _ => {}
        });
        self.fileutils = includes;
        // A name set from another that holds a fetch fetches too, to a
        // few rounds.
        for _ in 0..MAX_FETCH_ROUNDS {
            let mut more = false;
            for (left, right) in &fetching {
                let name = self.text(*left).to_string();
                if !self.fetched.contains(&name) && self.fetches(*right) {
                    self.fetched.insert(name);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
    }

    /// Whether `node` holds what fetches code from the network.
    ///
    /// Such a node holds `Net::HTTP`, `URI`, `OpenURI` or an HTTP client, a URL
    /// of `http:`, `https:` or `ftp:`, or a name set to one of those.
    pub(super) fn fetches(&self, node: Node<'_>) -> bool {
        let mut found = false;
        parse_budget::for_each_node(self.budget, node, |inner| {
            let text = self.text(inner);
            found |= match inner.kind() {
                node_kinds::SCOPE_RESOLUTION => text.trim_start_matches("::").starts_with("Net::"),
                node_kinds::CONSTANT => matches!(
                    text,
                    "URI" | "OpenURI" | "HTTParty" | "Faraday" | "RestClient" | "Excon" | "HTTP"
                ),
                node_kinds::STRING_CONTENT => {
                    let lower = text.trim_start().to_ascii_lowercase();
                    ["http://", "https://", "ftp://"]
                        .iter()
                        .any(|scheme| lower.starts_with(scheme))
                }
                node_kinds::IDENTIFIER => self.fetched.contains(text),
                _ => false,
            };
        });
        found
    }

    /// Reads the code Ruby runs past an `__END__` the grammar ends at.
    ///
    /// It is read again, as a `Code` act.
    ///
    /// The grammar ends the code at `__END__` wherever it starts a line's
    /// words. Ruby ends it only at one alone on its line, at its start. It
    /// reads on past any other (`__END__ x`, `  __END__`, `__END__\r…`). The
    /// code after such a one is code Ruby runs, read again as a `Code` act.
    pub(super) fn past_end(&mut self, root: Node<'_>) {
        let mut cursor = root.walk();
        let Some(rest) = root
            .named_children(&mut cursor)
            .find(|child| child.kind() == node_kinds::UNINTERPRETED)
        else {
            return;
        };
        let start = rest.start_byte();
        let text = self.text(rest);
        let keyword = start
            .checked_sub(7)
            .filter(|at| self.src.get(*at..start) == Some("__END__"));
        let alone = keyword.is_some_and(|at| {
            (at == 0 || self.src.as_bytes().get(at - 1) == Some(&b'\n'))
                && (text.is_empty() || text.starts_with('\n') || text.starts_with("\r\n"))
        });
        if !alone {
            self.act(Act::Code(Language::Ruby, text.to_string()));
        }
    }

    pub(super) fn visit(&mut self, node: Node<'_>) {
        // A keyword (`alias`) is the business of the node it is in.
        if !node.is_named() {
            return;
        }
        match node.kind() {
            node_kinds::CALL => self.call(node),
            node_kinds::SUBSHELL => {
                let parts = self.literal(node, 0);
                let script = path(parts.value(), self.text(node));
                self.act(Act::Script(script));
            }
            // `alias s system` calls `system` by another name.
            node_kinds::ALIAS | node_kinds::UNDEF => self.unread(node),
            node_kinds::ASSIGNMENT | node_kinds::OPERATOR_ASSIGNMENT => {
                let Some(left) = node.child_by_field_name("left") else {
                    return;
                };
                match left.kind() {
                    node_kinds::ELEMENT_REFERENCE => {
                        let object = left
                            .child_by_field_name("object")
                            .map_or("", |object| self.text(object));
                        if object.trim_start_matches("::") == "ENV" {
                            self.act(Act::Environment);
                        }
                    }
                    // `$LOAD_PATH = …`, `$: = …`: where a `require` looks.
                    node_kinds::GLOBAL_VARIABLE
                        if matches!(self.text(left), "$LOAD_PATH" | "$:" | "$-I") =>
                    {
                        self.unread(node);
                    }
                    _ => {}
                }
            }
            // `$LOAD_PATH << dir`: where a `require` looks.
            node_kinds::BINARY
                if node.child_by_field_name("left").is_some_and(|left| {
                    left.kind() == node_kinds::GLOBAL_VARIABLE
                        && matches!(self.text(left), "$LOAD_PATH" | "$:" | "$-I")
                }) =>
            {
                self.unread(node);
            }
            _ => {}
        }
    }

    /// Returns what the receiver of `call` is.
    pub(super) fn receiver(&mut self, call: Node<'_>) -> Receiver {
        let Some(receiver) = call.child_by_field_name("receiver") else {
            return Receiver::Kernel;
        };
        match receiver.kind() {
            node_kinds::SELF => Receiver::Kernel,
            node_kinds::CONSTANT | node_kinds::SCOPE_RESOLUTION => {
                let name = self.text(receiver).trim_start_matches("::");
                let name = match name {
                    "Kernel" => return Receiver::Kernel,
                    "FileUtils::Verbose" => "FileUtils",
                    other => other,
                };
                if name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
                {
                    Receiver::Named(name.to_string())
                } else {
                    Receiver::Value
                }
            }
            node_kinds::CALL => match self.pathname(receiver, 0) {
                Some(parts) => Receiver::Path(parts),
                None => Receiver::Value,
            },
            node_kinds::PARENTHESIZED_STATEMENTS if receiver.named_child_count() == 1 => {
                match receiver
                    .named_child(0)
                    .and_then(|inner| self.pathname(inner, 0))
                {
                    Some(parts) => Receiver::Path(parts),
                    None => Receiver::Value,
                }
            }
            _ => Receiver::Value,
        }
    }
}
