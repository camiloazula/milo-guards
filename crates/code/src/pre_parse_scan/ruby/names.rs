//! Names and bytes of Ruby code, as Ruby and the grammar's scanner read them.
//!
//! It says where a name ends, and what the grammar's scanner asks of the host's
//! C library about names.

use crate::pre_parse_scan::name_byte;

/// The bytes a Ruby operator method's name is made of (`def <=>`, `:[]=`).
pub(super) const RUBY_OPERATOR_NAME: &[u8] = b"+-*/%<>=!~^&|[]`@";

/// Returns where the last name of Ruby `text` that ends past ASCII starts.
///
/// Such a name holds a character past ASCII and ends at a `!` or a `:` (see
/// [`name_ends_past_ascii`]).
pub(super) fn last_name_ends_past_ascii(text: &[u8]) -> Option<usize> {
    let mut at = 0;
    let mut last = None;
    while at < text.len() {
        if name_byte(text[at]) {
            if name_ends_past_ascii(text, at) {
                last = Some(at);
            }
            at = ruby_name_end(text, at);
        } else {
            at += 1;
        }
    }
    last
}

/// Whether the name at `at` in Ruby `text` ends where the C library decides.
///
/// Such a name holds a character past ASCII and ends at a `!` (not `!=` or
/// `!~`) or a `:` (not `::`). There the grammar's scanner asks the host's C
/// library whether the name ends.
pub(super) fn name_ends_past_ascii(text: &[u8], at: usize) -> bool {
    let end = ruby_name_end(text, at);
    text[at..end].iter().any(|&b| b >= 0x80)
        && match text.get(end) {
            Some(b'!') => !matches!(text.get(end + 1), Some(b'=' | b'~')),
            Some(b':') => text.get(end + 1) != Some(&b':'),
            _ => false,
        }
}

/// Returns where the name at `at` in Ruby `text` ends.
///
/// A name is made of letters, digits, `_` and any byte past ASCII.
pub(super) fn ruby_name_end(text: &[u8], at: usize) -> usize {
    let mut end = at;
    while end < text.len() && name_byte(text[end]) {
        end += 1;
    }
    end
}

/// Whether the byte is white space as Ruby's lexer reads it.
///
/// Ruby's white space is a space, a tab, a line end, a carriage return, a form
/// feed or a vertical tab.
pub(crate) fn ruby_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// Whether the escape whose letter is at `at` takes the character after it.
///
/// The letter is the byte after a backslash. Ruby reads `\c`, `\C-` and `\M-`
/// with the character after them, a quote too. This holds when that character
/// is not a letter or a digit.
pub(super) fn ruby_takes_next(text: &[u8], at: usize) -> bool {
    let after = |from: usize| text.get(from).is_some_and(u8::is_ascii_alphanumeric);
    let long = matches!(text.get(at), Some(b'C' | b'M')) && text.get(at + 1) == Some(&b'-');
    (text.get(at) == Some(&b'c') && !after(at + 1)) || (long && !after(at + 2))
}

/// Returns how long the escape at `at`, its `\`, is to tree-sitter-ruby.
///
/// The grammar's `escape_sequence` reads these:
/// - `\` and one character but `u`, `x` and an octal digit;
/// - `\x` and one or two hex digits;
/// - one to three octal digits;
/// - `\u` and four hex digits, or hex digits and spaces in braces.
///
/// It is `None` for an escape the grammar does not read.
pub(super) fn ruby_escape(text: &[u8], at: usize) -> Option<usize> {
    let rest = text.get(at + 1..)?;
    let first = *rest.first()?;
    let run = |from: usize, most: usize, ok: fn(&u8) -> bool| {
        rest.iter()
            .skip(from)
            .take(most)
            .take_while(|b| ok(b))
            .count()
    };
    match first {
        b'x' => match run(1, 2, u8::is_ascii_hexdigit) {
            0 => None,
            n => Some(2 + n),
        },
        b'0'..=b'7' => Some(1 + run(0, 3, |b| (b'0'..=b'7').contains(b))),
        b'u' if run(1, 4, u8::is_ascii_hexdigit) == 4 => Some(6),
        b'u' if rest.get(1) == Some(&b'{') => {
            let inner = run(2, usize::MAX, |b| b.is_ascii_hexdigit() || *b == b' ');
            (inner > 0 && rest.get(2 + inner) == Some(&b'}')).then_some(3 + inner + 1)
        }
        b'u' => None,
        other => Some(1 + utf8_len(other)),
    }
}

/// Returns how many bytes the UTF-8 character that starts with `byte` takes.
pub(super) fn utf8_len(byte: u8) -> usize {
    match byte {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}
