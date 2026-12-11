//! The scan of JavaScript code: how deep its brackets, templates and JSX
//! nest, told apart from regular expressions and divisions, and how many
//! times an `await` stands before a `/`, counted in one pass over its
//! bytes before a grammar reads it.

use super::{
    host, name_byte, odd_at, opening, raw_awaits, raw_depth, Frame, Next, Scanned, Stack,
    MAX_ODD_SPACES,
};

/// The keywords after which JavaScript reads an operand: a `/` after one
/// starts a regular expression.
const OPERAND_KEYWORDS: [&[u8]; 14] = [
    b"return",
    b"typeof",
    b"instanceof",
    b"in",
    b"new",
    b"delete",
    b"void",
    b"throw",
    b"case",
    b"do",
    b"else",
    b"extends",
    b"export",
    b"default",
];

/// The names that are keywords in some places and names in others: a `/`
/// after one may be either.
const EITHER_KEYWORDS: [&[u8]; 4] = [b"await", b"yield", b"of", b"let"];

/// The keywords whose `(` opens the head of a statement: a `/` after its
/// `)` starts a regular expression.
const HEAD_KEYWORDS: [&[u8]; 4] = [b"if", b"while", b"for", b"with"];

/// Whether `text` at `at` ends a line, as JavaScript ends one: `\n`, `\r`,
/// U+2028 or U+2029.
fn line_end(text: &[u8], at: usize) -> bool {
    matches!(text[at], b'\n' | b'\r') || line_end_unicode(text, at)
}

/// Whether U+2028 or U+2029 stands at `at` in `text`.
fn line_end_unicode(text: &[u8], at: usize) -> bool {
    text[at..].starts_with("\u{2028}".as_bytes()) || text[at..].starts_with("\u{2029}".as_bytes())
}

/// Where the white space and comments at `at` in JavaScript `code` end, and
/// how many spaces of [`odd_space`] were among them, outside the comments.
fn blank(code: &str, at: usize) -> (usize, usize) {
    let text = code.as_bytes();
    let mut odd = 0;
    let mut end = at;
    while end < text.len() {
        if text[end..].starts_with(b"//") {
            while end < text.len() && !line_end(text, end) {
                end += 1;
            }
        } else if text[end..].starts_with(b"/*") {
            end = text[end + 2..]
                .windows(2)
                .position(|pair| pair == b"*/")
                .map_or(text.len(), |found| end + 2 + found + 2);
        } else if text[end].is_ascii_whitespace() {
            end += 1;
        } else if let Some(len) = odd_at(code, end) {
            if end > 0 || text[end] != 0xef {
                odd += 1;
            }
            end += len;
        } else {
            break;
        }
    }
    (end, odd)
}

/// What a scan of JavaScript `code` finds.
///
/// Its marks are the times an `await` stands before a `/` (see
/// [`raw_awaits`]), counted on the bytes alone.
///
/// Its depth counts the brackets of code left open, and each template and
/// `${…}` field. Strings, comments, templates' text, regular expressions
/// and the text of JSX are passed over, and each JSX element and `{…}` in
/// one counts. Where it cannot tell a regular expression from a division (a
/// `/` after a `}`, or after `await`, `yield`, `of` or `let`), or JSX from a
/// `<` (at the start of a line after a value), it only counts more: to the
/// end of the line every opener counts, no closer closes and nothing is
/// passed over; and to the end of the code if that line holds a template, a
/// block comment, a backslash or a `<`, which a line's end may not end. The
/// depth counted on the bytes alone ([`raw_depth`]) holds where this reads
/// the text otherwise than the grammar does.
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(crate) fn javascript(code: &str) -> Scanned {
    let text = code.as_bytes();
    let marks = raw_awaits(code);
    let mut stack = Stack::default();
    let mut next = Next::Operand;
    // Whether the scan is unsure of what the text is, to the end of the
    // line or to the end of the code.
    let mut unsure = false;
    let mut unsure_to_end = false;
    // Whether the last word was a keyword whose `(` heads a statement, and
    // whether a `.` came last (a member's name is no keyword).
    let mut head = false;
    let mut member = false;
    let mut odd = 0;
    // The bytes the scan reads as code.
    let mut code_at = vec![false; text.len()];
    let mut at = 0;
    // The grammar reads a hashbang after the white space and the comments
    // that start the code too (a byte-order mark, a line, a space).
    let (lead, spaces) = blank(code, 0);
    if text[lead..].starts_with(b"#!") {
        odd += spaces;
        at = lead;
        while at < text.len() && !line_end(text, at) {
            at += 1;
        }
    }
    while at < text.len() && !stack.too_deep() && odd <= MAX_ODD_SPACES {
        let byte = text[at];
        if unsure {
            if let Some(len) = odd_at(code, at) {
                odd += 1;
                at += len;
                continue;
            }
            if line_end(text, at) && !unsure_to_end {
                unsure = false;
                next = Next::Either;
            } else {
                match byte {
                    b'(' | b'[' | b'{' => stack.push(Frame::Bracket(byte, false)),
                    b'`' | b'\\' | b'<' => unsure_to_end = true,
                    b'/' if text.get(at + 1) == Some(&b'*') => unsure_to_end = true,
                    _ => {}
                }
            }
            at += 1;
            continue;
        }
        if stack.top() == Some(Frame::Tag) {
            let (blank_end, spaces) = blank(code, at);
            if blank_end > at {
                // A tag may hold comments: none of it ends the tag.
                odd += spaces;
                at = blank_end;
                continue;
            }
            match byte {
                b'<' => stack.push(Frame::Tag),
                b'/' if text.get(at + 1) == Some(&b'>') => {
                    stack.pop();
                    at += 1;
                    if stack.top() != Some(Frame::Children) {
                        next = Next::Operator;
                    }
                }
                b'>' => {
                    stack.pop();
                    stack.push(Frame::Children);
                }
                b'{' => {
                    stack.push(Frame::Field);
                    next = Next::Operand;
                }
                b'"' | b'\'' => {
                    at += 1;
                    while at < text.len() && text[at] != byte {
                        at += 1;
                    }
                }
                _ => {}
            }
            at += 1;
            continue;
        }
        if stack.top() == Some(Frame::Children) {
            match byte {
                b'{' => {
                    stack.push(Frame::Field);
                    next = Next::Operand;
                }
                b'<' if text.get(at + 1) == Some(&b'/') => {
                    while at < text.len() && text[at] != b'>' {
                        at += 1;
                    }
                    stack.pop();
                    if stack.top() != Some(Frame::Children) {
                        next = Next::Operator;
                    }
                }
                b'<' => stack.push(Frame::Tag),
                _ => {}
            }
            at += 1;
            continue;
        }
        if stack.top() == Some(Frame::Template) {
            match byte {
                b'\\' => at += 1,
                b'`' => {
                    stack.pop();
                    next = Next::Operator;
                }
                b'$' if text.get(at + 1) == Some(&b'{') => {
                    stack.push(Frame::Field);
                    next = Next::Operand;
                    at += 1;
                }
                _ => {}
            }
            at += 1;
            continue;
        }
        code_at[at] = true;
        let (blank_end, spaces) = blank(code, at);
        if blank_end > at {
            odd += spaces;
            // A line's end after a value may end a statement, after which
            // a `/` starts a regular expression; or not, when the next line
            // goes on with it: either.
            if next == Next::Operator && (at..blank_end).any(|i| line_end(text, i)) {
                next = Next::Either;
            }
            at = blank_end;
            continue;
        }
        if name_byte(byte) || byte == b'$' || byte == b'#' || byte == b'\\' {
            let start = at;
            while at < text.len()
                && (name_byte(text[at]) || matches!(text[at], b'$' | b'#'))
                && odd_at(code, at).is_none()
            {
                at += 1;
            }
            if text.get(at) == Some(&b'\\') || start == at {
                // An escape in a name (`aw\u0061it`): a name, never a
                // keyword.
                at = (at + 1).min(text.len());
                next = Next::Operator;
                member = false;
                head = false;
                continue;
            }
            let word = &text[start..at];
            // `for await (…)` heads a statement too.
            head = !member && (HEAD_KEYWORDS.contains(&word) || (head && word == b"await"));
            next = if member || byte.is_ascii_digit() {
                Next::Operator
            } else if OPERAND_KEYWORDS.contains(&word) {
                Next::Operand
            } else if EITHER_KEYWORDS.contains(&word) {
                Next::Either
            } else {
                Next::Operator
            };
            member = false;
            if byte.is_ascii_digit() && matches!(text.get(at), Some(b'.')) {
                // The fraction of a number: `1.5`, `1.e3`.
                at += 1;
                while at < text.len() && (name_byte(text[at]) || text[at] == b'.') {
                    at += 1;
                }
            }
            continue;
        }
        if text[at..].starts_with(b"<!--") || text[at..].starts_with(b"-->") {
            match next {
                // Where an operand goes, an HTML-like comment, to the end
                // of the line, as tree-sitter-javascript reads one.
                Next::Operand => {
                    // It runs to a line feed or U+2028, U+2029, not to a
                    // carriage return.
                    while at < text.len() && !(text[at] == b'\n' || line_end_unicode(text, at)) {
                        at += 1;
                    }
                    continue;
                }
                // After a value, `<`, `!`, `--` or `--`, `>`.
                Next::Operator => {}
                Next::Either => {
                    unsure = true;
                    unsure_to_end = true;
                    continue;
                }
            }
        }
        let was_head = head;
        head = false;
        member = false;
        match byte {
            b'\'' | b'"' => {
                at += 1;
                while at < text.len() && !matches!(text[at], b'\n' | b'\r') && text[at] != byte {
                    if text[at] == b'\\' {
                        at += 1;
                        // A line break of a carriage return and a line feed
                        // (or `?` and a line feed, as the grammar's escape
                        // sequence is written) is one escape.
                        if matches!(text.get(at), Some(b'\r' | b'?'))
                            && text.get(at + 1) == Some(&b'\n')
                        {
                            at += 1;
                        }
                    }
                    at += 1;
                }
                next = Next::Operator;
            }
            b'`' => {
                stack.push(Frame::Template);
                next = Next::Operand;
            }
            b'/' => match next {
                Next::Operand => {
                    at += 1;
                    let mut class = false;
                    // The grammar's pattern runs to a line feed, no other
                    // line's end.
                    while at < text.len() && text[at] != b'\n' {
                        match text[at] {
                            b'\\' => at += 1,
                            b'[' => class = true,
                            b']' => class = false,
                            b'/' if !class => break,
                            _ => {}
                        }
                        at += 1;
                    }
                    next = Next::Operator;
                }
                Next::Operator => next = Next::Operand,
                Next::Either => {
                    unsure = true;
                    continue;
                }
            },
            b'(' => {
                stack.push(Frame::Bracket(b'(', was_head));
                next = Next::Operand;
            }
            b'[' | b'{' => {
                stack.push(Frame::Bracket(byte, false));
                next = Next::Operand;
            }
            b')' | b']' | b'}' => {
                next = match stack.top() {
                    Some(Frame::Bracket(open, heads)) if open == opening(byte) => {
                        stack.pop();
                        if heads {
                            Next::Operand
                        } else if byte == b'}' {
                            // A block, after which a `/` starts a regular
                            // expression, or an object, after which it
                            // divides.
                            Next::Either
                        } else {
                            Next::Operator
                        }
                    }
                    Some(Frame::Field) if byte == b'}' => {
                        stack.pop();
                        Next::Operator
                    }
                    _ => Next::Operator,
                };
            }
            b'?' if text.get(at + 1) == Some(&b'?') => {
                at += 1;
                next = Next::Operand;
            }
            b'?' if text.get(at + 1) == Some(&b'.')
                && !text.get(at + 2).is_some_and(u8::is_ascii_digit) =>
            {
                at += 1;
                member = true;
                next = Next::Operator;
            }
            b'?' | b':' | b',' | b';' => next = Next::Operand,
            b'.' if text[at..].starts_with(b"...") => {
                at += 2;
                next = Next::Operand;
            }
            b'.' if text.get(at + 1).is_some_and(u8::is_ascii_digit) => {
                at += 1;
                while at < text.len() && name_byte(text[at]) {
                    at += 1;
                }
                next = Next::Operator;
                continue;
            }
            b'.' => {
                member = true;
                next = Next::Operator;
            }
            b'+' | b'-' if text.get(at + 1) == Some(&byte) => {
                // `++` and `--` after a value leave a value.
                at += 1;
                if next != Next::Operator {
                    next = Next::Operand;
                }
            }
            b'<' if text.get(at + 1) == Some(&b'<') => {
                at += 1;
                next = Next::Operand;
            }
            b'<' if next != Next::Operator
                && text.get(at + 1).is_some_and(|&b| {
                    b.is_ascii_alphabetic() || b"_$>".contains(&b) || b >= 0x80
                }) =>
            {
                if next == Next::Operand {
                    // A JSX element: its tag, then its children.
                    stack.push(Frame::Tag);
                } else {
                    // JSX, or a `<` that goes on from the line before.
                    unsure = true;
                    unsure_to_end = true;
                    continue;
                }
            }
            _ => next = Next::Operand,
        }
        at += 1;
    }
    Scanned {
        depth: stack.most,
        marks,
        odd,
        backticks: 0,
        raw_depth: raw_depth(text, &code_at, false),
        raw_marks: marks,
        classed: host::javascript(code),
    }
}

/// Why the reader does not read JavaScript `code` that holds a character a
/// grammar's scanner reads by the host's C library, in words, or `None` when
/// it holds none.
pub(crate) fn javascript_refusal(code: &str) -> Option<&'static str> {
    (host::javascript(code) > 0)
        .then_some("holds a character that some systems read as a space or a letter")
}
