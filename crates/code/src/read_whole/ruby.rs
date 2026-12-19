//! Ruby code read whole.

use tree_sitter::Node;

use crate::parse_budget::{Budget, Parsed};
use crate::{walk, Ancestor};

use super::{has_statement, plain_name, shallow, text};
use crate::ruby::node_kinds;

/// The calls of a name alone that only compute and print, in Ruby.
#[cfg(feature = "ruby")]
pub(super) const RUBY_CALLS: [&str; 8] = [
    "puts", "print", "p", "format", "sprintf", "Integer", "Float", "String",
];

/// The methods the code may call on a value it made.
///
/// The value is a string, a number, an array or a hash.
#[cfg(feature = "ruby")]
pub(super) const RUBY_METHODS: [&str; 71] = [
    "to_s",
    "to_i",
    "to_f",
    "to_a",
    "inspect",
    "length",
    "size",
    "upcase",
    "downcase",
    "capitalize",
    "swapcase",
    "strip",
    "lstrip",
    "rstrip",
    "chomp",
    "chop",
    "chars",
    "bytes",
    "lines",
    "split",
    "join",
    "reverse",
    "include?",
    "start_with?",
    "end_with?",
    "index",
    "rindex",
    "count",
    "sub",
    "gsub",
    "tr",
    "center",
    "ljust",
    "rjust",
    "first",
    "last",
    "min",
    "max",
    "sum",
    "sort",
    "uniq",
    "zero?",
    "even?",
    "odd?",
    "abs",
    "round",
    "floor",
    "ceil",
    "push",
    "pop",
    "shift",
    "unshift",
    "empty?",
    "nil?",
    "succ",
    "pred",
    "ord",
    "chr",
    "keys",
    "values",
    "key?",
    "freeze",
    "frozen?",
    "between?",
    "divmod",
    "pow",
    "concat",
    "squeeze",
    "flatten",
    "compact",
    "hex",
];

/// The methods of `File` the code may call.
///
/// They read or write the one file they are given.
#[cfg(feature = "ruby")]
pub(super) const RUBY_FILE_METHODS: [&str; 5] = ["read", "readlines", "write", "exist?", "file?"];

/// Whether a call of `File`'s methods opens one named file only to read.
///
/// It names the one file it opens, and gives it options that only read.
///
/// The file is named by a string written whole that does not start with `|`.
/// Written whole means no `#{` and no escape (`"\x7c"` is `|`). `read` and
/// `readlines` take a hash of `chomp`, `encoding`, `external_encoding` and
/// `binmode` only. Any other key may be a `mode` or `flags` that writes. A hash
/// splat, or a dynamic hash, may hold them.
#[cfg(feature = "ruby")]
pub(super) fn ruby_file_call(call: Node<'_>, code: &str) -> bool {
    let Some(arguments) = call.child_by_field_name("arguments") else {
        return false;
    };
    let mut cursor = arguments.walk();
    let mut args = arguments.named_children(&mut cursor);
    let Some(path) = args.next() else {
        return false;
    };
    let path_text = text(path, code);
    if path.kind() != node_kinds::STRING
        || path_text.contains(['\\', '#'])
        || path_text
            .get(1..)
            .is_some_and(|inner| inner.starts_with('|'))
    {
        return false;
    }
    let reads = call
        .child_by_field_name("method")
        .is_some_and(|method| matches!(text(method, code), "read" | "readlines"));
    let reading_key = |pair: Node<'_>| {
        pair.child_by_field_name("key").is_some_and(|key| {
            matches!(
                text(key, code)
                    .trim_start_matches(':')
                    .trim_end_matches(':')
                    .trim_matches(['"', '\'']),
                "chomp" | "encoding" | "external_encoding" | "binmode"
            )
        })
    };
    args.all(|arg| match arg.kind() {
        node_kinds::PAIR => !reads || reading_key(arg),
        node_kinds::HASH => {
            let mut inner = arg.walk();
            let all = arg
                .named_children(&mut inner)
                .all(|pair| pair.kind() == node_kinds::PAIR && (!reads || reading_key(pair)));
            all
        }
        node_kinds::HASH_SPLAT_ARGUMENT | node_kinds::BLOCK_ARGUMENT => false,
        // A read is given its length, its offset, a separator and its options
        // only as literals. Any other value (a local, a call, a conditional)
        // may be the hash of a mode that writes. Ruby 2 takes such a hash for
        // keywords.
        node_kinds::STRING | node_kinds::INTEGER | node_kinds::NIL => true,
        _ => !reads,
    })
}

/// Whether `Math::name` is a constant Ruby code may use.
#[cfg(feature = "ruby")]
pub(super) fn ruby_math_constant(name: &str) -> bool {
    matches!(name, "PI" | "E")
}

/// Whether `Math.name` is a method Ruby code may call.
#[cfg(feature = "ruby")]
pub(super) fn ruby_math_method(name: &str) -> bool {
    matches!(
        name,
        "sqrt"
            | "cbrt"
            | "sin"
            | "cos"
            | "tan"
            | "atan"
            | "atan2"
            | "exp"
            | "log"
            | "log2"
            | "log10"
            | "hypot"
    )
}

/// Whether `code` is Ruby code that is read whole.
///
/// It must fit the Python and JavaScript subset, for Ruby.
///
/// Its text is ASCII, so no encoding reads it otherwise. A name is a local only
/// past an assignment to it, as Ruby reads one. Any other is a call of a method
/// of that name. It holds no constant but `Math`, and no global or instance
/// variable. It holds no block, and no `%` literal, heredoc, regular
/// expression, command string or symbol with `#{…}`.
#[cfg(feature = "ruby")]
pub(super) fn ruby(code: &str, budget: &Budget) -> bool {
    if !code.is_ascii() || crate::ruby::shebang_runs_more(code) {
        return false;
    }
    let Parsed::Tree(tree) = crate::ruby::parse(budget, code) else {
        return false;
    };
    let root = tree.root_node();
    if !has_statement(root, node_kinds::COMMENT) {
        return false;
    }
    // Where each name the code sets is first set: past it, the name is a
    // local.
    let mut assigned: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut clean = true;
    walk(budget, root, |node, field, above| {
        let target = matches!(
            (above.last().map(|a| a.node.kind()), field),
            (
                Some(node_kinds::ASSIGNMENT | node_kinds::OPERATOR_ASSIGNMENT),
                Some("left")
            ) | (Some(node_kinds::LEFT_ASSIGNMENT_LIST), _)
        );
        if target && node.kind() == node_kinds::IDENTIFIER {
            let name = text(node, code);
            clean &= plain_name(name)
                && !name.starts_with('_')
                && !name.contains('$')
                && !RUBY_CALLS.contains(&name);
            assigned
                .entry(name.to_string())
                .or_insert(node.start_byte());
        }
        clean
    });
    if !clean {
        return false;
    }
    let mut whole = true;
    walk(budget, root, |node, field, above| {
        whole = shallow(above) && ruby_node(node, field, above, code, &assigned);
        whole
    });
    whole
}

/// Whether the grammar and Ruby read an escape to the same length.
///
/// The escape is one of a double-quoted string. The safe ones are a backslash
/// and a letter of the short list (`\n`, `\s`, `\\`, `\"`, `\#`, …), and an
/// escaped line end. They are also one to three octal digits, `\x` and one or
/// two hex digits, and `\u` and four. The grammar reads a backslash and one
/// character, but for the codes, so `\c`, `\C` and `\M` end where the next
/// character does. Ruby reads each with the character after it, a quote too
/// (`\c"`, `\C-"`, `\M-"`). So a string the grammar closes at the next quote
/// runs on in Ruby. The code in between is part of the string to the grammar,
/// and is run by Ruby. Any other escape (`\z`, `\8`, `\u{…}`) is left to Ruby.
#[cfg(feature = "ruby")]
pub(super) fn escape_reads_alike(escape: &str) -> bool {
    let Some(rest) = escape.strip_prefix('\\') else {
        return false;
    };
    let up_to = |digits: &str, most: usize, radix: u32| {
        !digits.is_empty() && digits.len() <= most && digits.chars().all(|c| c.is_digit(radix))
    };
    let exactly = |digits: &str, count: usize, radix: u32| {
        digits.len() == count && digits.chars().all(|c| c.is_digit(radix))
    };
    match rest {
        "n" | "t" | "s" | "r" | "e" | "a" | "b" | "f" | "v" | "\\" | "\"" | "'" | "#" | "\n"
        | "\r" => true,
        _ => {
            if let Some(hex) = rest.strip_prefix('x') {
                up_to(hex, 2, 16)
            } else if let Some(hex) = rest.strip_prefix('u') {
                exactly(hex, 4, 16)
            } else {
                up_to(rest, 3, 8)
            }
        }
    }
}

/// Whether a comment is one Ruby reads as the grammar does.
///
/// Such a comment is a `#` comment, or an embedded document that starts at
/// `=begin` and white space. The document ends at its last line, which starts
/// with `=end` and white space, with no other `=end` in it. The grammar ends a
/// document at the first `=end`, in a line or at its start, and Ruby does not.
/// Code Ruby runs is then a string to the grammar.
#[cfg(feature = "ruby")]
pub(super) fn ruby_comment(comment: &str) -> bool {
    if !comment.starts_with('=') {
        return true;
    }
    let space = |rest: &str| {
        rest.chars()
            .next()
            .is_none_or(|c| c.is_ascii_whitespace() || c == '\u{b}')
    };
    let (Some(first), Some(last)) = (comment.find('\n'), comment.rfind('\n')) else {
        return false;
    };
    comment.strip_prefix("=begin").is_some_and(space)
        && comment[last + 1..].strip_prefix("=end").is_some_and(space)
        && !comment[first + 1..=last].contains("=end")
}

#[cfg(feature = "ruby")]
pub(super) fn ruby_node(
    node: Node<'_>,
    field: Option<&str>,
    above: &[Ancestor<'_>],
    code: &str,
    assigned: &std::collections::HashMap<String, usize>,
) -> bool {
    // A token (`(`, `,`, an operator) is the business of the node it is in.
    if !node.is_named() {
        return true;
    }
    let parent = above.last().map(|ancestor| ancestor.node.kind());
    match node.kind() {
        node_kinds::COMMENT => ruby_comment(text(node, code)),
        node_kinds::ESCAPE_SEQUENCE => escape_reads_alike(text(node, code)),
        node_kinds::PROGRAM
        | node_kinds::INTEGER
        | node_kinds::FLOAT
        | node_kinds::TRUE
        | node_kinds::FALSE
        | node_kinds::NIL
        | node_kinds::STRING_CONTENT
        | node_kinds::INTERPOLATION
        | node_kinds::ARGUMENT_LIST
        | node_kinds::ARRAY
        | node_kinds::HASH
        | node_kinds::HASH_KEY_SYMBOL
        | node_kinds::SIMPLE_SYMBOL
        | node_kinds::PARENTHESIZED_STATEMENTS
        | node_kinds::CONDITIONAL
        | node_kinds::IF
        | node_kinds::UNLESS
        | node_kinds::THEN
        | node_kinds::ELSE
        | node_kinds::ELSIF
        | node_kinds::IF_MODIFIER
        | node_kinds::UNLESS_MODIFIER
        | node_kinds::LEFT_ASSIGNMENT_LIST
        | node_kinds::RIGHT_ASSIGNMENT_LIST
        | node_kinds::ELEMENT_REFERENCE
        | node_kinds::EMPTY_STATEMENT => true,
        // A key with its value: `{exit:}`, a key alone, calls the method of
        // its name when no local holds it.
        node_kinds::PAIR => node.child_by_field_name("value").is_some(),
        // A string between quotes: `%q(…)` and the like are not read whole.
        node_kinds::STRING => node
            .child(0)
            .is_some_and(|open| matches!(text(open, code), "\"" | "'")),
        node_kinds::BINARY => node
            .child_by_field_name("operator")
            .is_some_and(|operator| ruby_binary_operator(text(operator, code))),
        node_kinds::UNARY => node
            .child_by_field_name("operator")
            .is_some_and(|operator| matches!(text(operator, code), "!" | "-" | "+" | "~" | "not")),
        node_kinds::ASSIGNMENT => {
            node.child_by_field_name("right").is_some()
                && node.child_by_field_name("left").is_some_and(|left| {
                    matches!(
                        left.kind(),
                        node_kinds::IDENTIFIER | node_kinds::LEFT_ASSIGNMENT_LIST
                    )
                })
        }
        node_kinds::OPERATOR_ASSIGNMENT => node
            .child_by_field_name("left")
            .is_some_and(|left| left.kind() == node_kinds::IDENTIFIER),
        node_kinds::IDENTIFIER => ruby_identifier(node, field, parent, code, assigned),
        node_kinds::CONSTANT => ruby_constant(text(node, code), field, parent),
        node_kinds::SCOPE_RESOLUTION => {
            node.child_by_field_name("scope")
                .is_some_and(|scope| text(scope, code) == "Math")
                && node
                    .child_by_field_name("name")
                    .is_some_and(|name| ruby_math_constant(text(name, code)))
        }
        node_kinds::CALL => ruby_call(node, code, assigned),
        _ => false,
    }
}

/// Whether `operator` is a binary operator the reading allows.
#[cfg(feature = "ruby")]
fn ruby_binary_operator(operator: &str) -> bool {
    matches!(
        operator,
        "+" | "-"
            | "*"
            | "/"
            | "%"
            | "**"
            | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "<=>"
            | "&&"
            | "||"
            | "and"
            | "or"
            | "&"
            | "|"
            | "^"
            | "<<"
            | ">>"
    )
}

/// Whether a name is one the reading allows.
///
/// Such a name is a method's name, a name being assigned, or a local read after
/// the code first sets it.
#[cfg(feature = "ruby")]
fn ruby_identifier(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    code: &str,
    assigned: &std::collections::HashMap<String, usize>,
) -> bool {
    let name = text(node, code);
    // A method's name may end in `?` (`zero?`); the call holds it to
    // the list.
    if (parent, field) == (Some(node_kinds::CALL), Some("method")) {
        return plain_name(name.strip_suffix('?').unwrap_or(name));
    }
    plain_name(name)
        && match (parent, field) {
            (Some(node_kinds::ASSIGNMENT | node_kinds::OPERATOR_ASSIGNMENT), Some("left"))
            | (Some(node_kinds::LEFT_ASSIGNMENT_LIST), _) => true,
            // A local, past where the code first sets it.
            _ => assigned
                .get(name)
                .is_some_and(|first| *first < node.start_byte()),
        }
}

/// Whether a constant is one the reading allows: `Math` and `File`, where
/// they are named.
#[cfg(feature = "ruby")]
fn ruby_constant(name: &str, field: Option<&str>, parent: Option<&str>) -> bool {
    match (parent, field) {
        (Some(node_kinds::CALL), Some("method")) => true,
        (Some(node_kinds::CALL), Some("receiver")) => matches!(name, "Math" | "File"),
        (Some(node_kinds::SCOPE_RESOLUTION), Some("scope")) => name == "Math",
        (Some(node_kinds::SCOPE_RESOLUTION), Some("name")) => true,
        _ => false,
    }
}

/// Whether a call is one the reading allows, by its receiver and its name.
#[cfg(feature = "ruby")]
fn ruby_call(
    node: Node<'_>,
    code: &str,
    assigned: &std::collections::HashMap<String, usize>,
) -> bool {
    if node.child_by_field_name("block").is_some() {
        return false;
    }
    let Some(method) = node.child_by_field_name("method") else {
        return false;
    };
    let name = text(method, code);
    if node
        .child_by_field_name("operator")
        .is_some_and(|operator| text(operator, code) == "::")
    {
        return false;
    }
    match node.child_by_field_name("receiver") {
        None => RUBY_CALLS.contains(&name) && !assigned.contains_key(name),
        Some(receiver) if receiver.kind() == node_kinds::CONSTANT => match text(receiver, code) {
            "Math" => ruby_math_method(name),
            // The files it opens are the reader's acts. The path must be
            // written whole and be no command. Ruby 2.5 and before, and
            // JRuby, run `File.read('|cmd')`. The mode must only read.
            "File" => RUBY_FILE_METHODS.contains(&name) && ruby_file_call(node, code),
            _ => false,
        },
        Some(_) => RUBY_METHODS.contains(&name),
    }
}
