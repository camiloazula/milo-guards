//! The arguments and strings of a Ruby call.
//!
//! They are as the grammar and the language give them.

use tree_sitter::Node;

use crate::parse_budget;

use super::node_kinds;

/// Returns the arguments of `call`, as the grammar gives them.
pub(super) fn arguments(call: Node<'_>) -> Vec<Node<'_>> {
    let Some(list) = call.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    let found: Vec<Node<'_>> = list
        .named_children(&mut cursor)
        .filter(|node| node.kind() != node_kinds::COMMENT)
        .collect();
    found
}

/// Returns the name a hash's key gives (`chdir:`, `:chdir`, `"chdir"`).
pub(super) fn key_name<'s>(key: Node<'_>, code: &'s str) -> &'s str {
    let text = parse_budget::text(&key, code);
    text.trim_start_matches(':')
        .trim_end_matches(':')
        .trim_matches(['"', '\''])
}

/// Returns the byte that closes a `%` literal opened by `open`.
pub(super) fn closing(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    }
}

/// Returns the text of a single-quoted string as Ruby reads it.
///
/// `\\` is a backslash. A backslash before a delimiter is the delimiter. The
/// delimiters are the quote, or a `%q` literal's opening and closing ones. Any
/// other backslash is itself.
pub(super) fn unescape_single(content: &str, open: char, close: char) -> String {
    let mut text = String::with_capacity(content.len());
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(&next) = chars.peek() {
                if next == '\\' || next == open || next == close {
                    text.push(next);
                    chars.next();
                    continue;
                }
            }
        }
        text.push(c);
    }
    text
}

/// What an escape of a double-quoted string stands for.
pub(super) enum Escape {
    Char(char),
    Dropped,
}

/// Returns the character a double-quoted string's escape stands for, if the
/// reader knows it.
///
/// It is none for a backslash before a line's end, which Ruby drops with it. It
/// is `None` for a code (`\x41`, `\u{…}`, `\101`, `\C-a`), which the reader
/// does not work out.
pub(super) fn unescape(escape: &str) -> Option<Escape> {
    let mut chars = escape.chars();
    if chars.next() != Some('\\') {
        return None;
    }
    let c = chars.next()?;
    let rest = chars.as_str();
    if c == '\n' && rest.is_empty() || c == '\r' && rest == "\n" {
        return Some(Escape::Dropped);
    }
    if !rest.is_empty() {
        return None;
    }
    Some(Escape::Char(match c {
        'n' => '\n',
        't' => '\t',
        's' => ' ',
        'r' => '\r',
        'e' => '\u{1b}',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'v' => '\u{b}',
        'u' | 'x' | 'C' | 'M' | 'c' | '0'..='7' => return None,
        other => other,
    }))
}
