//! Reading a word or a string into the text PowerShell gives a command.
//!
//! That covers escapes, expansions, comma lists, and the names and values the
//! grammar leaves bare.

use tree_sitter::Node;

use super::quoting::variable_word;
use super::session::place_variable;
use super::PowerShellWalker;
use crate::powershell::node_kinds;
use crate::unit::{self, Arg, Split, StringTemplate};
use crate::words::source_text;

/// Returns the one named child of `node`, when it has just one.
pub(super) fn only_child(node: Node<'_>) -> Option<Node<'_>> {
    (node.named_child_count() == 1)
        .then(|| node.named_child(0))
        .flatten()
}

/// Binds the argument after a colon parameter (`-Name:value`) to that parameter.
///
/// A colon right after a parameter binds the next argument to it, and the
/// parameter ends in `:`.
pub(super) fn attach_colon(args: &mut [Arg]) {
    if let Some(Arg::Known(param)) = args.last_mut() {
        if param.starts_with('-') && !param.ends_with(':') {
            param.push(':');
        }
    }
}

/// Whether a bare word holds an expansion PowerShell puts its value in.
///
/// PowerShell's escape character is the backtick: `` `$ `` is `$`. The value
/// is put in argument mode, as in a double-quoted string (`of=$d`,
/// `x${d}`, `x$($d)`). It is `Some(true)` when one runs a command, and `None`
/// when there is none. A `$` after a backtick or inside single quotes is text.
/// So is one that starts no name (`a$`, `$:`).
fn bare_expansion(source: &str) -> Option<bool> {
    let mut found = None;
    let mut single = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => single = !single,
            '`' if !single => {
                chars.next();
            }
            '$' if !single => match chars.peek() {
                Some('(') => return Some(true),
                Some(&next)
                    if next.is_alphanumeric() || matches!(next, '_' | '{' | '?' | '^' | '$') =>
                {
                    found = Some(false);
                }
                _ => {}
            },
            _ => {}
        }
    }
    found
}

/// Returns the item of a word the grammar reads with the comma before it (`,~`).
///
/// It is the rest of the word, read as a bare word is. It is dynamic when it is
/// anything but plain text (`,'~'`, `,$h`), or nothing.
pub(super) fn comma_item(item: &str, source: &str) -> Arg {
    if item.is_empty() || item.contains(['\'', '"', '$', '(', ')', '{', '}', '@']) {
        Arg::Unknown(source.to_string())
    } else {
        Arg::Known(unescape(item))
    }
}

/// Returns a bare word as PowerShell passes it on: a backtick keeps the next
/// character.
pub(super) fn unescape(text: &str) -> String {
    source_text::unescape_with(text, '`')
}

/// What a parameter word is (`--execute='DROP TABLE t'`, `--command="… $t"`, `--command=$q`).
///
/// PowerShell hands a native program the word with its quotes taken off:
/// `--execute=DROP TABLE t`. A single-quoted part is as it is written. A
/// double-quoted part and the rest are expandable text, whose variables and
/// subexpressions it puts in. The grammar keeps the word whole, so it is
/// read here.
pub(super) struct Parameter {
    /// The text, each expansion in it standing as `${}`.
    pub(super) text: String,
    /// What a `` `u{…} `` made, as for [`unescape_expandable`].
    pub(super) made: Vec<char>,
    /// Whether it holds an expansion, and then whether one of them runs a
    /// command (`$(…)`).
    expands: Option<bool>,
}

/// Returns the parameter word `source` read (see [`Parameter`]).
///
/// The answer is `None` when a quote or an expansion is never closed. It is
/// `None` too when the word holds an expansion and a `$` or backtick of its
/// own, which a reader of its text would take for one.
fn quoted_parameter(source: &str) -> Option<Parameter> {
    if !source.contains(['\'', '"', '$']) {
        return Some(Parameter {
            text: unescape(source),
            made: Vec::new(),
            expands: None,
        });
    }
    let mut text = String::new();
    let mut made = Vec::new();
    let mut expands: Option<bool> = None;
    // Whether the text holds a `$` or a backtick that is no expansion.
    let mut odd = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' => {
                let next = chars.next();
                odd |= matches!(next, Some('$' | '`'));
                text.extend(next);
            }
            '$' => match expansion(&mut chars)? {
                ParameterDollar::Itself => {
                    odd = true;
                    text.push('$');
                }
                ParameterDollar::Variable => {
                    text.push_str("${}");
                    expands = expands.or(Some(false));
                }
                ParameterDollar::Runs => {
                    text.push_str("${}");
                    expands = Some(true);
                }
            },
            '\'' => odd |= read_single_quoted(&mut chars, &mut text)?,
            '"' => read_double_quoted(&mut chars, &mut text, &mut made, &mut expands, &mut odd)?,
            c => text.push(c),
        }
    }
    if expands.is_some() && odd {
        return None;
    }
    Some(Parameter {
        text,
        made,
        expands,
    })
}

/// Reads a single-quoted string of a parameter word into `text`.
///
/// Reading starts after its opening quote. The answer is whether it holds a `$`
/// or a backtick. It is `None` when the string is never closed.
fn read_single_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    text: &mut String,
) -> Option<bool> {
    let mut odd = false;
    loop {
        match chars.next()? {
            '\'' if chars.peek() == Some(&'\'') => {
                chars.next();
                text.push('\'');
            }
            '\'' => return Some(odd),
            c => {
                odd |= matches!(c, '$' | '`');
                text.push(c);
            }
        }
    }
}

/// Reads a double-quoted string of a parameter word, after its opening
/// quote, into `text`.
///
/// Each expansion is written as `${}`. What each `` `u{…} `` made goes in
/// `made`. It is `None` when the string is never closed.
fn read_double_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    text: &mut String,
    made: &mut Vec<char>,
    expands: &mut Option<bool>,
    odd: &mut bool,
) -> Option<()> {
    // The plain text since the last expansion, read with its
    // backticks when the expansion or the closing quote ends it.
    let mut inner = String::new();
    let mut plain = |inner: &mut String, text: &mut String, odd: &mut bool| {
        let (part, splits) = unescape_expandable(inner);
        *odd |= part.contains(['$', '`']);
        text.push_str(&part);
        made.extend(splits);
        inner.clear();
    };
    loop {
        match chars.next()? {
            '`' => {
                inner.push('`');
                inner.push(chars.next()?);
            }
            '"' if chars.peek() == Some(&'"') => {
                chars.next();
                inner.push('"');
            }
            '"' => break,
            '$' => match expansion(chars)? {
                ParameterDollar::Itself => inner.push('$'),
                ParameterDollar::Variable => {
                    plain(&mut inner, text, odd);
                    text.push_str("${}");
                    *expands = expands.or(Some(false));
                }
                ParameterDollar::Runs => {
                    plain(&mut inner, text, odd);
                    text.push_str("${}");
                    *expands = Some(true);
                }
            },
            c => inner.push(c),
        }
    }
    plain(&mut inner, text, odd);
    Some(())
}

/// Whether the parameter word `source` ends in a `$` that is not escaped.
///
/// The grammar ends such a word before a `(` or `{`.
pub(super) fn ends_in_dollar(source: &str) -> bool {
    let Some(head) = source.strip_suffix('$') else {
        return false;
    };
    head.chars().rev().take_while(|c| *c == '`').count() % 2 == 0
}

/// Returns the parameter word `whole` that the grammar split after its `$`, at
/// `split`.
///
/// Examples are `--execute=$(gc x.sql)` and `--execute=${q}`. It is a template
/// whose last expansion runs a command when `runs`. Otherwise it is dynamic.
pub(super) fn joined_dollar(whole: &str, split: usize, runs: bool) -> Arg {
    let head = whole.get(..split.saturating_sub(1)).unwrap_or_default();
    match quoted_parameter(head) {
        Some(Parameter {
            mut text, expands, ..
        }) if expands.is_some() || !text.contains(['$', '`']) => {
            text.push_str("${}");
            Arg::Template {
                text,
                source: whole.into(),
                runs: runs || expands == Some(true),
            }
        }
        _ => Arg::Unknown(whole.to_string()),
    }
}

/// What a `$` starts in a parameter word.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ParameterDollar {
    /// A subexpression (`$(…)`), which runs a command.
    Runs,
    /// A variable: `$q`, `${q}`, `$env:Q`.
    Variable,
    /// Nothing: the `$` is itself.
    Itself,
}

/// Returns what the `$` just read starts in a parameter word, read past it.
///
/// The answer is `None` when a subexpression or `${` is never closed.
pub(super) fn expansion(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<ParameterDollar> {
    match chars.peek() {
        Some('(') => {
            let mut depth = 0usize;
            loop {
                match chars.next()? {
                    '(' => depth += 1,
                    ')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return Some(ParameterDollar::Runs);
                        }
                    }
                    _ => {}
                }
            }
        }
        Some('{') => loop {
            if chars.next()? == '}' {
                return Some(ParameterDollar::Variable);
            }
        },
        Some(c) if c.is_alphanumeric() || matches!(c, '_' | '?' | '^' | '$') => {
            let special = matches!(c, '?' | '^' | '$');
            chars.next();
            if !special {
                while chars
                    .peek()
                    .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ':'))
                {
                    chars.next();
                }
            }
            Some(ParameterDollar::Variable)
        }
        _ => Some(ParameterDollar::Itself),
    }
}

/// Returns what a backtick makes of the text in an expandable string or here-string.
///
/// `` `n `` is a line break, `` `t `` a tab, `` `u{1F600} `` a character. Any
/// other character after it is itself (`` `$ ``, `` `" ``).
///
/// The second value holds each character a `` `u{…} `` made that PowerShell
/// reads as more than a character once the text is run as code. Such a
/// character is a space that is not an ASCII one, or a dash or a quote that
/// looks like another. As an argument the string is the text it holds. But read
/// again as a script, it is not the words it runs as.
fn unescape_expandable(text: &str) -> (String, Vec<char>) {
    let mut splits = Vec::new();
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '`' {
            value.push(c);
            continue;
        }
        let Some(next) = chars.next() else { break };
        match next {
            '0' => value.push('\0'),
            'a' => value.push('\x07'),
            'b' => value.push('\x08'),
            'e' => value.push('\x1b'),
            'f' => value.push('\x0c'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            'v' => value.push('\x0b'),
            'u' if chars.peek() == Some(&'{') => {
                chars.next();
                let mut digits = String::new();
                while let Some(digit) = chars.next_if(char::is_ascii_hexdigit) {
                    digits.push(digit);
                }
                let closed = chars.next_if_eq(&'}').is_some();
                let decoded = u32::from_str_radix(&digits, 16)
                    .ok()
                    .filter(|_| closed)
                    .and_then(char::from_u32);
                if let Some(decoded) = decoded {
                    if splits_words(decoded) {
                        splits.push(decoded);
                    }
                    value.push(decoded);
                } else {
                    // Not a character: PowerShell does not run the line.
                    value.push_str("`u{");
                    value.push_str(&digits);
                    if closed {
                        value.push('}');
                    }
                }
            }
            other => value.push(other),
        }
    }
    (value, splits)
}

/// Whether PowerShell reads `c`, run as code, as something other than the character it is.
///
/// - a space that is not an ASCII one splits words: U+00A0, U+0085, U+1680,
///   U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000;
/// - a dash (U+2013 to U+2015) starts a parameter;
/// - a typographic quote (U+2018 to U+201E) opens or closes a string.
///
/// The guard's own read of a nested line does not know them. So a script
/// with one in it is not read.
fn splits_words(c: char) -> bool {
    (!c.is_ascii() && c.is_whitespace())
        || matches!(c, '\u{2013}'..='\u{2015}' | '\u{2018}'..='\u{201e}')
}

/// Returns the path a bare word that is a variable and a path names (`$HOME\.ssh\x`).
///
/// The grammar reads such a word as something it cannot see into. The path
/// is given when the variable is one the guard names and the line does not
/// set. It is the place and the rest.
pub(crate) fn bare_path(source: &str, split: &Split) -> Option<String> {
    let chars: Vec<char> = source.chars().collect();
    if variable_word(&chars, 0)? != chars.len() {
        return None;
    }
    let end = source
        .find(['\\', '/'])
        .filter(|end| source[..*end].starts_with('$'))?;
    let lower = source[..end].to_ascii_lowercase();
    let name = lower
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| lower.strip_prefix('$'))?;
    if split.is_reassigned(name) {
        return None;
    }
    Some(format!("{}{}", place_variable(name)?, &source[end..]))
}

/// Returns the word an option is, when its attached value is a variable and
/// path.
///
/// An example is `--post-file=$HOME\.ssh\id_rsa`. PowerShell expands the
/// variable in it as it does in any bare word. The program reads what
/// follows the `=` as a path of its own.
///
/// When [`bare_path`] spells the place out, the word is known:
/// `--post-file=~\.ssh\id_rsa`. When it does not, the value is a path under a
/// dynamic folder. The folder is a variable that names no place, or one the
/// line sets. The rules that follow a secret read such a path by the name it
/// ends in, as they read `$d/.env` in a POSIX shell.
///
/// An option is a `-` or `--` and a plain name (see [`unit::attached`]).
/// Anything else in the word stays as it was read.
pub(super) fn attached_path(source: &str, split: &Split) -> Option<Arg> {
    let (option, value) = unit::attached(source)?;
    if !value.starts_with('$') {
        return None;
    }
    if let Some(path) = bare_path(value, split) {
        return Some(Arg::Known(format!("{option}={path}")));
    }
    let chars: Vec<char> = value.chars().collect();
    if variable_word(&chars, 0)? != chars.len() {
        return None;
    }
    let (_, rest) = value.split_once(['\\', '/'])?;
    let rest = unescape(rest.trim_start_matches(['\\', '/']));
    Some(Arg::Template {
        text: format!("{option}={}/{rest}", crate::arg::OPAQUE),
        source: source.into(),
        runs: false,
    })
}

/// Returns the items of a bare word the grammar reads whole despite a comma.
///
/// An example is `--post-file=.env,x`. The word is split at each comma that
/// is not quoted, escaped, or inside an expansion or brackets. The answer
/// is `None` when there is none.
pub(super) fn comma_items(source: &str) -> Option<Vec<&str>> {
    if !source.contains(',') || ends_in_dollar(source) {
        return None;
    }
    let mut items = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut quote = None;
    let mut chars = source.char_indices();
    while let Some((at, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '`') => {
                chars.next();
            }
            (Some('"'), '"') => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(' | '{' | '[') => depth += 1,
            (None, ')' | '}' | ']') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                items.push(&source[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if items.is_empty() {
        return None;
    }
    items.push(&source[start..]);
    Some(items)
}

impl PowerShellWalker<'_> {
    pub(super) fn name(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        match node.kind() {
            node_kinds::COMMAND_NAME => Arg::Known(unescape(source)),
            node_kinds::COMMAND_NAME_EXPR | node_kinds::PATH_COMMAND_NAME => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                match children.as_slice() {
                    [] => Arg::Known(unescape(source)),
                    [only] => self.name(*only),
                    _ => Arg::Unknown(source.to_string()),
                }
            }
            _ => self.expr(node),
        }
    }

    /// Returns a value: a token, a string, or a variable the guard can name.
    ///
    /// Anything computed is dynamic.
    pub(super) fn expr(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        // An option with a path attached (`--post-file=$HOME/.env`) is read for the
        // path before anything else. Not written as `if let` guards on the
        // arms: they are stable only from Rust 1.95, newer than the oldest the
        // crates support (`rust-version`), and clippy does not catch them.
        match node.kind() {
            node_kinds::GENERIC_TOKEN => self.token(source),
            node_kinds::COMMAND_PARAMETER => self.parameter_word(source),
            node_kinds::INTEGER_LITERAL
            | node_kinds::DECIMAL_INTEGER_LITERAL
            | node_kinds::HEXADECIMAL_INTEGER_LITERAL
            | node_kinds::REAL_LITERAL => Arg::Known(source.to_string()),
            node_kinds::UNARY_EXPRESSION | node_kinds::ARRAY_LITERAL_EXPRESSION => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                match children.as_slice() {
                    [only] => self.expr(*only),
                    _ => Arg::Unknown(source.to_string()),
                }
            }
            node_kinds::STRING_LITERAL => self.string(node),
            node_kinds::VARIABLE => self.variable(source),
            node_kinds::MEMBER_ACCESS => match node.named_child(0) {
                Some(object)
                    if object.kind() == node_kinds::VARIABLE
                        && self.is_item(unit::text(&object, self.source)) =>
                {
                    Arg::Input
                }
                _ => Arg::Unknown(source.to_string()),
            },
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// Returns a bare word (`x`, `$HOME/x`).
    ///
    /// It is text written out, or a template of the expansions in it. A path
    /// attached to an option is read first (see [`Self::expr`]).
    fn token(&self, source: &str) -> Arg {
        match bare_expansion(source) {
            None => Arg::Known(unescape(source)),
            Some(runs) => {
                let attached = if runs {
                    None
                } else {
                    attached_path(source, self.split)
                };
                attached.unwrap_or_else(|| Arg::Template {
                    text: unescape(source),
                    source: source.into(),
                    runs,
                })
            }
        }
    }

    /// Returns a word the grammar reads as a parameter (`-x`, `--x=$HOME/y`).
    ///
    /// It may be quoted in part.
    fn parameter_word(&self, source: &str) -> Arg {
        match attached_path(source, self.split) {
            Some(word) => word,
            None => match quoted_parameter(source) {
                Some(Parameter {
                    text,
                    made,
                    expands: None,
                }) => {
                    self.split.note_splitting(&made);
                    Arg::Known(text)
                }
                Some(Parameter {
                    text,
                    expands: Some(runs),
                    ..
                }) => Arg::Template {
                    text,
                    source: source.into(),
                    runs,
                },
                None => Arg::Unknown(source.to_string()),
            },
        }
    }

    pub(super) fn string(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        let Some(literal) = node.named_child(0) else {
            return Arg::Unknown(source.to_string());
        };
        let text = unit::text(&literal, self.source);
        match literal.kind() {
            node_kinds::VERBATIM_STRING_CHARACTERS => Arg::Known(
                text.strip_prefix('\'')
                    .and_then(|inner| inner.strip_suffix('\''))
                    .unwrap_or(text)
                    .replace("''", "'"),
            ),
            node_kinds::EXPANDABLE_STRING_LITERAL | node_kinds::EXPANDABLE_HERE_STRING_LITERAL => {
                self.expandable_string(literal, source)
            }
            node_kinds::VERBATIM_HERE_STRING_CHARACTERS => Arg::Known(
                text.trim_start_matches("@'")
                    .trim_end_matches("'@")
                    .trim_matches(['\r', '\n'])
                    .to_string(),
            ),
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// Returns the value of the double-quoted string or here-string `literal`.
    ///
    /// It is written `source`. It is known when each variable in it is.
    fn expandable_string(&self, literal: Node<'_>, source: &str) -> Arg {
        // `"…"` or `@"` … `"@`.
        let here = literal.kind() == node_kinds::EXPANDABLE_HERE_STRING_LITERAL;
        let quotes = if here { 2 } else { 1 };
        let start = literal.start_byte() + quotes;
        let end = literal.end_byte().saturating_sub(quotes).max(start);
        let mut value = String::new();
        let mut nulls = false;
        let mut splits = Vec::new();
        let mut at = start;
        let mut cursor = literal.walk();
        for child in literal.named_children(&mut cursor) {
            let (before, made) =
                unescape_expandable(source_text::slice(self.source, at..child.start_byte()));
            splits.extend(made);
            value.push_str(&before);
            if child.kind() != node_kinds::VARIABLE {
                return self.unknown_string(literal, source);
            }
            match self.variable(unit::text(&child, self.source)) {
                // Inside a string `$null` is the empty string, so
                // `"$null\Windows"` is `\Windows`.
                Arg::Null => nulls = true,
                Arg::Known(text) => value.push_str(&text),
                Arg::Unknown(_) | Arg::Template { .. } | Arg::Input => {
                    return self.unknown_string(literal, source);
                }
            }
            at = child.end_byte();
        }
        let (rest, made) = unescape_expandable(source_text::slice(self.source, at..end));
        splits.extend(made);
        value.push_str(&rest);
        // A string of nothing but `$null` is still the null value.
        if nulls && value.is_empty() {
            return Arg::Null;
        }
        let value = if here {
            // The lines between the two markers.
            value.trim_matches(['\r', '\n']).to_string()
        } else {
            value.replace("\"\"", "\"")
        };
        // The value is the string as an argument; only a script read
        // from it is not what it says (see `Split::note_splitting`).
        self.split.note_splitting(&splits);
        Arg::Known(value)
    }

    /// Returns a double-quoted string or here-string whose value is dynamic.
    ///
    /// Its text is noted as a template (see `Split::powershell_template`).
    fn unknown_string(&self, literal: Node<'_>, source: &str) -> Arg {
        self.split.note_template(source, self.template(literal));
        Arg::Unknown(source.to_string())
    }

    /// Returns the text the expandable string or here-string `literal` holds, as a template.
    ///
    /// Each variable and subexpression in it stands as `${}`. With it comes
    /// whether it holds a subexpression, which runs a command. The answer is
    /// `None` when it holds anything else. It is `None` too when it holds a
    /// `$` or backtick of its own (an escaped `` `$ ``, a lone `$`). A reader
    /// of the text would take those for an expansion.
    fn template(&self, literal: Node<'_>) -> Option<StringTemplate> {
        let here = literal.kind() == node_kinds::EXPANDABLE_HERE_STRING_LITERAL;
        let quotes = if here { 2 } else { 1 };
        let start = literal.start_byte() + quotes;
        let end = literal.end_byte().saturating_sub(quotes).max(start);
        let mut text = String::new();
        let mut runs = false;
        let mut at = start;
        let mut cursor = literal.walk();
        let plain = |part: &str, text: &mut String| {
            let (part, _) = unescape_expandable(part);
            let part = if here {
                part
            } else {
                part.replace("\"\"", "\"")
            };
            if part.contains(['$', '`']) {
                return false;
            }
            text.push_str(&part);
            true
        };
        for child in literal.named_children(&mut cursor) {
            if !matches!(
                child.kind(),
                node_kinds::VARIABLE | node_kinds::SUB_EXPRESSION
            ) || !plain(self.source.get(at..child.start_byte())?, &mut text)
            {
                return None;
            }
            runs |= child.kind() == node_kinds::SUB_EXPRESSION;
            text.push_str("${}");
            at = child.end_byte();
        }
        if !plain(self.source.get(at..end)?, &mut text) {
            return None;
        }
        let text = if here {
            text.trim_matches(['\r', '\n']).to_string()
        } else {
            text
        };
        Some(StringTemplate { text, runs })
    }

    /// Returns a word after `--%` with each `%NAME%` in it put in.
    ///
    /// A variable that names a known place is that place. Any other is dynamic,
    /// and so is one the line sets. A `%` with no name after it is text.
    pub(super) fn environment(&self, word: &str) -> Arg {
        let mut value = String::with_capacity(word.len());
        let mut rest = word;
        while let Some(at) = rest.find('%') {
            value.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let Some(end) = after.find('%').filter(|&end| end > 0) else {
                value.push('%');
                rest = after;
                continue;
            };
            let name = &after[..end];
            match crate::cmd::place(name) {
                Some(place) if !self.split.is_reassigned(&format!("env:{name}")) => {
                    value.push_str(place);
                }
                _ => return Arg::Unknown(word.to_string()),
            }
            rest = &after[end + 1..];
        }
        value.push_str(rest);
        Arg::Known(value)
    }

    /// Whether `node` gives a native program nothing.
    ///
    /// It does when it is:
    /// - the variable `$null`, in any case or as `${null}`, not in a string;
    /// - an empty `$()` or `@()`;
    /// - a pipeline that ends in `Out-Null`;
    /// - one of these in parentheses or a subexpression (`(Out-Null)`,
    ///   `$($null)`).
    pub(super) fn is_null(&self, node: Node<'_>) -> bool {
        let mut node = node;
        for _ in 0..unit::MAX_TREE_DEPTH {
            match node.kind() {
                node_kinds::ARRAY_LITERAL_EXPRESSION
                | node_kinds::UNARY_EXPRESSION
                | node_kinds::PARENTHESIZED_EXPRESSION
                | node_kinds::STATEMENT_LIST
                | node_kinds::PIPELINE
                | node_kinds::LOGICAL_EXPRESSION
                | node_kinds::BITWISE_EXPRESSION
                | node_kinds::COMPARISON_EXPRESSION
                | node_kinds::ADDITIVE_EXPRESSION
                | node_kinds::MULTIPLICATIVE_EXPRESSION
                | node_kinds::FORMAT_EXPRESSION
                | node_kinds::RANGE_EXPRESSION => match only_child(node) {
                    Some(only) => node = only,
                    None => return false,
                },
                node_kinds::SUB_EXPRESSION | node_kinds::ARRAY_EXPRESSION => match only_child(node)
                {
                    Some(only) => node = only,
                    None => return node.named_child_count() == 0,
                },
                // A pipeline gives what its last stage does.
                node_kinds::PIPELINE_CHAIN => {
                    let count = node.named_child_count();
                    match node
                        .named_child(u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX))
                    {
                        Some(last) if last.kind() == node_kinds::COMMAND => {
                            return self.command_key(last).as_deref() == Some("out-null")
                        }
                        Some(only) if count == 1 => node = only,
                        _ => return false,
                    }
                }
                node_kinds::COMMAND => {
                    return self.command_key(node).as_deref() == Some("out-null")
                }
                node_kinds::VARIABLE => {
                    return matches!(self.variable(unit::text(&node, self.source)), Arg::Null)
                }
                _ => return false,
            }
        }
        false
    }

    pub(super) fn is_item(&self, source: &str) -> bool {
        self.item.is_some()
            && matches!(
                source.to_ascii_lowercase().as_str(),
                "$_" | "$psitem" | "${_}" | "${psitem}"
            )
    }

    /// Returns the variables that name a known place, as paths the resolver reads.
    ///
    /// The `$_` inside a `ForEach-Object` block is the pipeline's input.
    pub(super) fn variable(&self, source: &str) -> Arg {
        if self.is_item(source) {
            return Arg::Input;
        }
        let lower = source.to_ascii_lowercase();
        let name = lower
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| lower.strip_prefix('$'))
            .unwrap_or_default();
        if name == "null" {
            return Arg::Null;
        }
        if self.split.is_reassigned(name) {
            return Arg::Unknown(source.to_string());
        }
        let Some(value) = place_variable(name) else {
            return Arg::Unknown(source.to_string());
        };
        Arg::Known(value.to_string())
    }
}
