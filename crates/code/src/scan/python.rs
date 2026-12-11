//! The scan of Python code: how deep its brackets, strings and replacement
//! fields nest, and how many stars stand after an operator, counted in one
//! pass over its bytes before a grammar reads it.

use super::{
    name_byte, odd_at, opening, raw_depth, raw_stars, Frame, Scanned, Stack, MAX_ODD_SPACES,
    MAX_STARS_AFTER_OPERATORS, STARLESS_KEYWORDS,
};

/// What a scan of Python `code` finds.
///
/// Its depth counts the brackets of code left open, and each string and
/// replacement field of a format string a field holds, as Python's own
/// tokenizer reads them: a string ends at its quote (in a raw string too, a
/// backslash keeps the character after it from ending it), a format string's
/// fields are code (`{{` is text), and a comment runs to the end of its
/// line.
///
/// Its marks are the stars (`*`, not `**`) that stand directly after an
/// operator (`+ - * / % @ & | ^ ~ < > ! =`, and `**`, but not after an
/// assignment, plain or augmented, which may unpack) or after a keyword of
/// [`STARLESS_KEYWORDS`]: `+*a`, `a == *b`, `not *a`, `@*a`. A starred
/// expression stands after an opening bracket, a comma, a colon, an
/// assignment (`x = *a, b`, `x += *a,`) or `in`, `for`, `return`, `yield`,
/// `lambda`, `import` or `except`, and those are not counted, nor is a star
/// in a string or a comment (but one in a replacement field is).
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(crate) fn python(code: &str) -> Scanned {
    let text = code.as_bytes();
    let operator = |byte: u8| b"+-*/%@&|^~<>=!".contains(&byte);
    let mut stack = Stack::default();
    let mut marks = 0;
    let mut at = 0;
    // The last byte of code that is no space, the word it ends, if any,
    // and whether the last `=` was an assignment, not `==` or `<=`.
    let mut last = b'\n';
    let mut word: &[u8] = b"";
    let mut word_end = 0;
    let mut assigned = false;
    let mut odd = 0;
    let mut backticks = 0;
    // The bytes the scan reads as code.
    let mut code_at = vec![false; text.len()];
    while at < text.len()
        && !stack.too_deep()
        && marks <= MAX_STARS_AFTER_OPERATORS
        && odd <= MAX_ODD_SPACES
        && backticks == 0
    {
        let byte = text[at];
        match stack.top() {
            Some(Frame::Text {
                quote,
                triple,
                format,
            }) => {
                if byte == b'\\' {
                    // A backslash keeps the character after it from ending
                    // the string, raw or not; a `{` after it still opens a
                    // field.
                    let next = text.get(at + 1).copied();
                    at += if matches!(next, Some(b'\\' | b'\'' | b'"' | b'\n' | b'\r')) {
                        2
                    } else {
                        1
                    };
                    continue;
                }
                if byte == quote && (!triple || text[at..].starts_with(&[quote; 3])) {
                    stack.pop();
                    at += if triple { 3 } else { 1 };
                    last = b'"';
                    word = b"";
                    continue;
                }
                // A line's end does not end a string of one quote: Python
                // takes it for an error, after which the reader reads
                // nothing, and tree-sitter-python reads on past one that
                // comes before anything else in the string (`'\n]'`).
                if format && byte == b'{' {
                    if text.get(at + 1) == Some(&b'{') {
                        at += 1;
                    } else {
                        stack.push(Frame::Field);
                        last = b'{';
                        word = b"";
                    }
                }
                at += 1;
                continue;
            }
            Some(Frame::Spec) => {
                match byte {
                    b'{' => {
                        stack.push(Frame::Field);
                        last = b'{';
                        word = b"";
                    }
                    b'}' => {
                        // The end of the field the specification is of.
                        stack.pop();
                        stack.pop();
                    }
                    // A quote is text to the grammar here: a specification
                    // ends at a `}`, never at a quote.
                    _ => {}
                }
                at += 1;
                continue;
            }
            _ => {}
        }
        code_at[at] = true;
        if byte == b'#' {
            while at < text.len() && text[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        if let Some(len) = odd_at(code, at) {
            // A space the grammar passes over, as it does any space; not a
            // byte-order mark that starts the code.
            if at > 0 || text[at] != 0xef {
                odd += 1;
            }
            at += len;
            continue;
        }
        if byte == b'`' {
            backticks += 1;
            at += 1;
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            // As tree-sitter-python reads a string's start: any run of the
            // letters `f`, `t`, `r`, `b` and `u`, in any case, directly
            // before its quote, and a format string if `f` or `t` is among
            // them.
            let prefixed =
                last == b'a' && word_end == at && word.iter().all(|b| b"ftrbuFTRBU".contains(b));
            let format = prefixed && word.iter().any(|b| b"ftFT".contains(b));
            let triple = text[at..].starts_with(&[byte; 3]);
            stack.push(Frame::Text {
                quote: byte,
                triple,
                format,
            });
            at += if triple { 3 } else { 1 };
            continue;
        }
        if name_byte(byte) {
            let start = at;
            while at < text.len() && name_byte(text[at]) && odd_at(code, at).is_none() {
                at += 1;
            }
            word = &text[start..at];
            word_end = at;
            last = b'a';
            continue;
        }
        match byte {
            b'*' if text.get(at + 1) == Some(&b'*') => {
                last = b'*';
                word = b"";
                at += 2;
                continue;
            }
            b'*' => {
                let after_operator = operator(last) && !(last == b'=' && assigned);
                if after_operator || STARLESS_KEYWORDS.contains(&word) {
                    marks += 1;
                }
            }
            b'(' | b'[' | b'{' => stack.push(Frame::Bracket(byte, false)),
            b')' | b']' | b'}' => match stack.top() {
                Some(Frame::Bracket(open, _)) if open == opening(byte) => {
                    stack.pop();
                }
                Some(Frame::Field) if byte == b'}' => {
                    stack.pop();
                }
                _ => {}
            },
            b':' if stack.top() == Some(Frame::Field) => stack.push(Frame::Spec),
            b'!' if stack.top() == Some(Frame::Field) && text.get(at + 1) != Some(&b'=') => {
                // A conversion (`!r`): its letter, then `:` or `}`.
                at += 2;
                continue;
            }
            _ => {}
        }
        if !byte.is_ascii_whitespace() && byte != b'\\' {
            if byte == b'=' {
                let before = at.checked_sub(1).map(|i| text[i]);
                let twice = |b: u8| at >= 2 && text[at - 2] == b;
                assigned = text.get(at + 1) != Some(&b'=')
                    && match before {
                        Some(b'=' | b'!' | b':') => false,
                        Some(b'<') => twice(b'<'),
                        Some(b'>') => twice(b'>'),
                        _ => true,
                    };
            }
            last = byte;
            word = b"";
        }
        at += 1;
    }
    Scanned {
        depth: stack.most,
        marks,
        odd,
        backticks,
        raw_depth: raw_depth(text, &code_at, true),
        raw_marks: raw_stars(code),
        classed: 0,
    }
}
