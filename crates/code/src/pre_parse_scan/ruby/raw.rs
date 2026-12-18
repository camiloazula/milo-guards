//! Ruby text that no context can hold, and the depth the raw scan reads.

use super::heredoc::ruby_doc_end;
use super::names::{ruby_space, ruby_takes_next};
use super::{
    ruby, MAX_HEREDOC_WORD, MAX_RUBY_HEREDOC_BYTES, MAX_RUBY_INTERPOLATIONS, MAX_RUBY_NESTING,
    MAX_RUBY_STATE,
};

/// What the raw text of Ruby code shows past what tree-sitter-ruby's scanner holds.
///
/// It is read with no context at all. So no reading of where a literal, a
/// comment or a heredoc starts and ends can hide it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RubyRaw {
    /// A `<<`, `<<-` or `<<~` followed by a word the scanner cannot hold.
    ///
    /// The word cannot be held when it is one of these:
    /// - unquoted, and longer than [`MAX_HEREDOC_WORD`] or not in ASCII;
    /// - quoted, and longer, not in ASCII, or across a line's end or the code's.
    ///
    /// A word longer than the scanner holds aborts the process.
    HeredocWord,
    /// More `#{` than [`MAX_RUBY_INTERPOLATIONS`].
    Interpolations,
    /// Heredocs that take more of the scanner's state than it may hold.
    ///
    /// They are as many heredocs as the `<<` of the text may start. They count
    /// when they take more than [`MAX_RUBY_HEREDOC_BYTES`] of the scanner's state.
    /// They also count when, with the literals the text may start, they take more
    /// than [`MAX_RUBY_STATE`].
    Heredocs,
    /// A `\c`, `\C-` or `\M-` followed by anything but a letter or a digit.
    ///
    /// Ruby reads the character after it as part of the escape, a quote, a `#` or
    /// a backslash too. The grammar reads the escape as two characters. So the two
    /// end a string, or start a field, at different places.
    Escape,
    /// An embedded document (`=begin`) the grammar ends elsewhere than Ruby
    /// (see [`ruby_doc_end`]).
    Doc,
    /// A `%` literal with a paired delimiter that may nest it past
    /// [`MAX_RUBY_NESTING`].
    Nesting,
}

/// Returns the first [`RubyRaw`] the raw `text` shows, if any.
#[expect(
    clippy::too_many_lines,
    reason = "a frozen hand-written lexer: its body is kept as it was"
)]
pub(crate) fn ruby_raw(text: &[u8]) -> Option<RubyRaw> {
    let word_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    let mut interpolations = 0;
    let mut heredoc_bytes = 0;
    // The bytes that start a literal in the scanner.
    let mut openers = 0;
    // Where the last embedded document read ends: the `=begin` in it are
    // its text.
    let mut doc_end = 0;
    // Whether the last byte may be a backslash that starts an escape, and
    // whether it may be one that does not.
    let mut escaping = false;
    let mut plain = true;
    // How many of each opener of a paired delimiter stand from each place
    // on, for a `%` literal that may run to the end of the code: counted
    // once, when one is met.
    let mut after: Vec<[usize; 4]> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let byte = text[at];
        if byte == b'#' && text.get(at + 1) == Some(&b'{') {
            interpolations += 1;
            if interpolations > MAX_RUBY_INTERPOLATIONS {
                return Some(RubyRaw::Interpolations);
            }
        }
        // Every `<<`, wherever it stands: in a literal, after a quote, a `#`
        // or a `.`, where Ruby starts no heredoc, the grammar may still read
        // one, as it does wherever the parser has met an error and takes any
        // token for valid (`''<<\`a` holds a heredoc's quoted word the
        // scanner cannot hold).
        if text[at..].starts_with(b"<<") {
            let mut start = at + 2;
            if matches!(text.get(start), Some(b'-' | b'~')) {
                start += 1;
            }
            match text.get(start).copied() {
                Some(quote @ (b'\'' | b'"' | b'`')) => {
                    let word = &text[start + 1..];
                    let end = word.iter().position(|&b| b == quote);
                    let held = end.is_some_and(|end| {
                        let word = &word[..end];
                        word.len() <= MAX_HEREDOC_WORD && word.is_ascii() && !word.contains(&b'\n')
                    });
                    if !held {
                        return Some(RubyRaw::HeredocWord);
                    }
                    heredoc_bytes += 4 + end.unwrap_or_default();
                }
                Some(b) if word_byte(b) => {
                    let len = text[start..].iter().take_while(|&&b| word_byte(b)).count();
                    let word = &text[start..start + len];
                    if len > MAX_HEREDOC_WORD || !word.is_ascii() {
                        return Some(RubyRaw::HeredocWord);
                    }
                    heredoc_bytes += 4 + len;
                }
                _ => {}
            }
        }
        if matches!(byte, b'"' | b'\'' | b'`' | b'/' | b'%') {
            openers += 1;
        }
        // The escapes Ruby reads with the character after them. `\C` and
        // `\M` with no `-` are an error in Ruby (nothing runs).
        // Which of the two readings of the backslashes so far the byte may
        // be in: after a backslash that starts an escape (`escaping`), or
        // not. A backslash after `#$` is also read as the global `$\`
        // interpolated, which ends no escape, to Ruby and to the scanner: both
        // readings are followed, so the escapes may pair up from any of the
        // backslashes of a run.
        if escaping && ruby_takes_next(text, at) {
            return Some(RubyRaw::Escape);
        }
        let after_hash_dollar = at >= 2 && &text[at - 2..at] == b"#$";
        let (was_plain, was_escaping) = (plain, escaping);
        escaping = was_plain && byte == b'\\';
        plain = was_escaping || (was_plain && (byte != b'\\' || after_hash_dollar));
        if heredoc_bytes > MAX_RUBY_HEREDOC_BYTES
            || (heredoc_bytes > 0 && 2 + 5 * openers + heredoc_bytes > MAX_RUBY_STATE)
        {
            return Some(RubyRaw::Heredocs);
        }
        // A `=begin` that does not start its line is a comment to the
        // grammar, though Ruby has an error there: not read.
        if byte == b'='
            && at >= doc_end
            && at > 0
            && text[at - 1] != b'\n'
            && text[at..].starts_with(b"=begin")
            && text.get(at + 6).is_none_or(|&b| ruby_space(b))
        {
            return Some(RubyRaw::Doc);
        }
        if byte == b'=' && (at == 0 || text[at - 1] == b'\n') && text[at..].starts_with(b"=begin") {
            // A `=begin` the grammar may read past a space is refused
            // wherever it stands, in a document too; the end of a document
            // is looked for once.
            if !text.get(at + 6).is_none_or(|&b| ruby_space(b)) {
                return Some(RubyRaw::Doc);
            }
            if at >= doc_end {
                match ruby_doc_end(text, at) {
                    Some(end) => doc_end = end,
                    None => return Some(RubyRaw::Doc),
                }
            }
        }
        if byte == b'%' && ruby_raw_nesting(text, at, &mut after) {
            return Some(RubyRaw::Nesting);
        }
        at += 1;
    }
    None
}

/// Whether the `%` at `at` may start a literal that nests too deep.
///
/// Too deep is past [`MAX_RUBY_NESTING`] of its paired delimiter. The openers
/// are counted from the `%` to where the delimiters close the literal. A
/// backslash and the byte after it are passed over. The scanner reads no
/// delimiter in an escape. An escape the grammar reads longer, `\u{…}`, holds
/// an opener for each closer.
///
/// A literal that reads `#{…}` may hold code with a closer the scanner does not
/// count. For one, every opener to the end of the code is counted.
pub(super) fn ruby_raw_nesting(text: &[u8], at: usize, after: &mut Vec<[usize; 4]>) -> bool {
    let mut start = at + 1;
    let kind = text.get(start).copied();
    if kind.is_some_and(|b| b"qQwWiIsrx".contains(&b)) {
        start += 1;
    }
    let Some(open) = text.get(start).copied() else {
        return false;
    };
    let (index, close) = match open {
        b'(' => (0, b')'),
        b'[' => (1, b']'),
        b'{' => (2, b'}'),
        b'<' => (3, b'>'),
        _ => return false,
    };
    let interp = !kind.is_some_and(|b| b"qwis".contains(&b));
    // The openers inside it, as the scanner counts its nesting.
    let (mut depth, mut opens) = (1_usize, 0_usize);
    let mut at = start + 1;
    while at < text.len() {
        let byte = text[at];
        // A `#{…}` field is code, whose closers the scanner does not count,
        // where this count, which does not read the field, may.
        if interp && byte == b'#' && text.get(at + 1) == Some(&b'{') {
            if after.is_empty() {
                *after = vec![[0; 4]; text.len() + 1];
                for from in (0..text.len()).rev() {
                    after[from] = after[from + 1];
                    if let Some(kind) = b"([{<".iter().position(|&o| o == text[from]) {
                        after[from][kind] += 1;
                    }
                }
            }
            return opens + after[at][index] > MAX_RUBY_NESTING;
        }
        if byte == b'\\' {
            at += 2;
            continue;
        }
        if byte == open {
            depth += 1;
            opens += 1;
            if opens > MAX_RUBY_NESTING {
                return true;
            }
        } else if byte == close {
            depth -= 1;
            if depth == 0 {
                return false;
            }
        }
        at += 1;
    }
    false
}

/// Returns why the scan refuses Ruby `code`, in words, when it does.
///
/// It names the refusals for what the grammar's scanner or the grammar reads
/// otherwise than Ruby, and for the host's C library. It does not name a
/// refusal for the depth of the code's openers, which the budget tells.
pub(crate) fn ruby_refusal(code: &str) -> Option<&'static str> {
    // Code the reader does not read for its length is not scanned.
    if code.len() > crate::parse_budget::longest() {
        return Some("is longer than the reader reads");
    }
    if let Some(raw) = ruby_raw(code.as_bytes()) {
        return Some(match raw {
            RubyRaw::HeredocWord => "has a heredoc word the grammar cannot hold",
            RubyRaw::Interpolations | RubyRaw::Heredocs | RubyRaw::Nesting => {
                "has more than the grammar's scanner holds"
            }
            RubyRaw::Doc => "has an embedded document the grammar ends before Ruby does",
            RubyRaw::Escape => "has an escape Ruby reads longer than the grammar",
        });
    }
    let scanned = ruby(code);
    if scanned.marks > 0 {
        return Some("has more than the grammar's scanner holds");
    }
    (scanned.classed > 0)
        .then_some("holds a character that some systems read as a space or a letter")
}

/// Returns the most brackets (`(`, `[`, `{`) left open at once in `text`.
///
/// They are counted on its bytes alone. Every opener counts, in strings and
/// comments too. A closer closes one opener, and the count never goes below
/// none.
pub(super) fn raw_depth(text: &[u8]) -> usize {
    let mut depth: usize = 0;
    let mut most = 0;
    for &byte in text {
        match byte {
            b'(' | b'[' | b'{' => {
                depth += 1;
                most = most.max(depth);
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    most
}
