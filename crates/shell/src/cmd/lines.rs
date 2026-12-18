//! Where a cmd line goes on or ends: carets, line breaks, labels and `rem`
//! comments.

use tree_sitter::Node;

use super::find_unquoted;
use crate::cmd::node_kinds;
use crate::unit;

/// The characters that end a built-in command's name where the line goes on.
///
/// Examples are `rem.x`, `rem/x`, `cd..` and `echo(x`. Cmd takes the name
/// before them.
pub(super) const REM_ENDS: &[char] = &['.', '\\', ':', '+', '/', '[', ']', ',', ';', '=', '('];

/// The characters that may make a line more than a label or comment.
///
/// The comment may be a `::` comment or a `rem` (see [`CmdWalker::skipped`]). The
/// characters are a quote, a variable, an operator, a parenthesis and a `'VBS`
/// marker.
pub(super) const MORE_THAN_SKIPPED: [char; 9] = ['"', '%', '&', '|', '<', '>', '(', ')', '\''];

/// The characters that end a command's name as a space does.
pub(super) const DELIMITERS: &[char] = &[',', ';', '='];

/// Whether the pieces of `source` that end at `end` and start at `start` touch.
///
/// They touch, as cmd reads them, when nothing is between them. They touch
/// too across a `^` and a line break. That joins the next line and escapes
/// its first character, so the word goes on (`r^<LF>d` is `rd`). The
/// grammar may take the `^` into the piece before it. It is then the last
/// character of that piece.
pub(super) fn touches(source: &str, end: usize, start: usize) -> bool {
    if end == start {
        return true;
    }
    let Some(before) = source.get(..start) else {
        return false;
    };
    let Some(caret) = before
        .strip_suffix("\r\n")
        .or_else(|| before.strip_suffix('\n'))
        .and_then(|line| line.strip_suffix('^'))
    else {
        return false;
    };
    // The caret escapes the line break, not another caret, and ends the
    // piece before or follows it.
    let escapes = caret.len() - caret.trim_end_matches('^').len();
    escapes % 2 == 0 && (caret.len() == end || caret.len() + 1 == end)
}

/// Whether a `^`, a line break and a blank follow a word.
///
/// The word ends at `end` in `source`.
///
/// The blank is a space or a tab. The grammar may have taken the `^` into
/// the word, so the one before `end` counts too.
pub(super) fn blank_after_join(source: &str, end: usize) -> bool {
    let join = |text: &str| {
        text.strip_prefix('^')
            .and_then(|rest| {
                rest.strip_prefix("\r\n")
                    .or_else(|| rest.strip_prefix('\n'))
            })
            .is_some_and(|rest| rest.starts_with([' ', '\t']))
    };
    source.get(end..).is_some_and(join)
        || source
            .get(end.saturating_sub(1)..)
            .is_some_and(|text| join(text) && source[..end].ends_with('^'))
}

/// Returns the first line of `text`, ending where no `^` joins the next line.
///
/// It ends at the first line break that no `^` joins to the next line.
///
/// A `^` before that caret escapes it, so the break ends the line.
pub(super) fn first_line(text: &str) -> &str {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '^' => {
                // The escaped character, a line break joined to the next line
                // among them, is part of this one.
                if let Some((_, '\r')) = chars.next() {
                    chars.next();
                }
            }
            '\n' => return &text[..at],
            _ => {}
        }
    }
    text
}

/// Whether `text` is one line to cmd and the grammar alike.
///
/// The `text` is lines that a caret joins.
///
/// Every line break in it must follow a `^` that joins the next line, but
/// for the one the text may end with. None of them may be followed by a
/// caret, a line break or a `%`. The caret before it escapes that, or may.
pub(super) fn one_line(text: &str) -> bool {
    let mut rest = text;
    while let Some((line, next)) = joined_split(rest) {
        if line.contains(['\r', '\n']) || next.starts_with(['\r', '\n', '^', '%']) {
            return false;
        }
        rest = next;
    }
    !rest.trim_end_matches(['\r', '\n']).contains(['\r', '\n'])
}

/// Returns the text of `text` after the first `^` that a line break follows.
///
/// That caret joins the next line to it. A `^` before it escapes this one,
/// so the break is a line's end.
pub(super) fn joined_rest(text: &str) -> Option<&str> {
    joined_split(text).map(|(_, rest)| rest)
}

/// Splits `text` as [`joined_rest`] does, keeping the text before the `^` that
/// joins.
pub(super) fn joined_split(text: &str) -> Option<(&str, &str)> {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if c != '^' {
            continue;
        }
        let rest = &text[at + 1..];
        match rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        {
            Some(rest) => return Some((&text[..at], rest)),
            None => {
                chars.next();
            }
        }
    }
    None
}

/// Whether `text` is more than a label when cmd runs it.
///
/// The `text` is a label or a `::` comment.
///
/// It is more when it holds:
/// - an `&`, `|`, `<` or `>` outside double quotes and not escaped with a
///   `^`;
/// - a `%` anywhere, since a variable may hold any of them;
/// - a `^` that joins the next line to it. That is a `^` at the end, or
///   before a line break inside; the grammar reads the break as a space
///   after it.
pub(super) fn holds_more(text: &str) -> bool {
    let text = text.trim_end_matches(['\r', '\n']);
    let carets = text.len() - text.trim_end_matches('^').len();
    text.contains('%')
        || carets % 2 == 1
        || text.contains("^\n")
        || text.contains("^\r\n")
        || find_unquoted(text, |c| matches!(c, '&' | '|' | '<' | '>')).is_some()
}

/// Whether `text`, a comment the grammar reads, is the `rem` command the guard trusts.
///
/// That is `rem`, with or without an `@`, in any case. Then comes a space, a
/// tab or the end of the line, as the grammar reads one. cmd takes more
/// spellings, which the guard judges as text cmd runs.
pub(super) fn is_rem(text: &str) -> bool {
    let rest = text.strip_prefix('@').unwrap_or(text);
    rest.get(..3)
        .is_some_and(|head| head.eq_ignore_ascii_case("rem"))
        && matches!(rest.as_bytes().get(3), None | Some(b' ' | b'\t'))
}

/// Whether the comment `node` follows a label in a `( … )` block.
///
/// Cmd runs the line after a label there as a command, even one that starts
/// with `::`.
pub(super) fn after_label(node: Node<'_>, source: &str) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == node_kinds::PARENTHESIZED)
        && node.prev_named_sibling().is_some_and(|before| {
            before.kind() == node_kinds::LABEL
                || (before.kind() == node_kinds::COMMENT
                    && unit::text(&before, source).starts_with(':'))
        })
}
