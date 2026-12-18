//! Scanning a text for what a reader skips or reads whole.
//!
//! It finds a shell expansion, a quoted string, a comment or a client command.

use super::tokenize::SqlQuoted;
use super::Nesting;

/// Returns where a shell expansion that starts at `at` in `chars` ends, if one does.
///
/// Examples are `$x`, `${x}`, `$(x)` and cmd's `%x%`.
pub(super) fn hole_end(chars: &[char], at: usize) -> Option<usize> {
    let open = |start: usize, open: char, close: char| {
        let mut depth = 0usize;
        for (offset, c) in chars.get(start..)?.iter().enumerate() {
            if *c == open {
                depth += 1;
            } else if *c == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(start + offset + 1);
                }
            }
        }
        // Not closed: the rest is the expansion.
        Some(chars.len())
    };
    // cmd's `%name%` and `%1`.
    if chars.get(at) == Some(&'%') {
        let mut end = at + 1;
        while chars
            .get(end)
            .is_some_and(|c| c.is_alphanumeric() || *c == '_')
        {
            end += 1;
        }
        if end == at + 1 {
            return None;
        }
        return Some(end + usize::from(chars.get(end) == Some(&'%')));
    }
    match chars.get(at + 1)? {
        '(' => open(at + 1, '(', ')'),
        '{' => open(at + 1, '{', '}'),
        c if c.is_alphanumeric() || *c == '_' => {
            let mut end = at + 1;
            while chars
                .get(end)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                end += 1;
            }
            Some(end)
        }
        '@' | '*' | '?' | '#' | '!' | '$' => Some(at + 2),
        _ => None,
    }
}

/// What a backslash inside a quoted string or name is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QuotedBackslash {
    /// It quotes the next character.
    Escapes,
    /// It is a backslash, as any other character is itself.
    Literal,
}

/// Returns the index after the quote that closes the one at `at`.
///
/// It is `None` when the quote is never closed. A doubled quote stays inside.
/// `backslash` says whether a backslash quotes the next character.
pub(super) fn quoted(chars: &[char], at: usize, backslash: QuotedBackslash) -> Option<usize> {
    let escapes = backslash == QuotedBackslash::Escapes;
    let quote = *chars.get(at)?;
    let mut i = at + 1;
    while let Some(&c) = chars.get(i) {
        if escapes && c == '\\' {
            i += 2;
        } else if c == quote {
            if chars.get(i + 1) == Some(&quote) {
                i += 2;
            } else {
                return Some(i + 1);
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Returns the index after the `]` that closes the `[` at `at`.
///
/// A `]]` stays inside. It is `None` when the `[` is never closed.
pub(super) fn bracketed(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while let Some(&c) = chars.get(i) {
        if c == ']' {
            if chars.get(i + 1) == Some(&']') {
                i += 2;
            } else {
                return Some(i + 1);
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Returns the index after the `psql` variable that starts at `at`.
///
/// Examples are `:name`, `:'name'` and `:"name"`. A quoted one runs to its
/// closing quote, or to the end when it has none.
pub(super) fn psql_variable_end(chars: &[char], at: usize) -> usize {
    if let Some(&quote @ ('\'' | '"')) = chars.get(at + 1) {
        return chars
            .get(at + 2..)
            .and_then(|rest| rest.iter().position(|c| *c == quote))
            .map_or(chars.len(), |close| at + 2 + close + 1);
    }
    let mut end = at + 1;
    while chars.get(end).is_some_and(|c| is_word_char(*c)) {
        end += 1;
    }
    end
}

/// Returns the index after the block comment that starts at `at`.
///
/// It is `None` when the comment is never closed. It is also `None` when
/// whether it nests is not known and it holds a second `/*`.
pub(super) fn block_comment(chars: &[char], at: usize, nesting: Nesting) -> Option<usize> {
    let mut depth = 1usize;
    let mut i = at + 2;
    loop {
        match (chars.get(i), chars.get(i + 1)) {
            (Some('*'), Some('/')) => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return Some(i);
                }
            }
            (Some('/'), Some('*')) if nesting != Nesting::No => {
                if nesting == Nesting::Unsure {
                    return None;
                }
                depth += 1;
                i += 2;
            }
            (Some(_), _) => i += 1,
            (None, _) => return None,
        }
    }
}

/// Returns the quoted text that runs from its opening quote at `at` to `end`.
///
/// `end` is the index after its closing quote.
pub(super) fn quote_of(
    chars: &[char],
    at: usize,
    end: usize,
    backslash: QuotedBackslash,
) -> SqlQuoted {
    let open = chars.get(at).copied().unwrap_or('\'');
    let close = if open == '[' { ']' } else { open };
    let inner: String = chars
        .get(at + 1..end.saturating_sub(1))
        .unwrap_or_default()
        .iter()
        .collect();
    SqlQuoted {
        body: inner.replace(&format!("{close}{close}"), &close.to_string()),
        string: open == '\'',
        escapes: backslash == QuotedBackslash::Escapes,
    }
}

pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Returns the line starting at `at`, and the index of its end.
pub(super) fn line(chars: &[char], at: usize) -> (String, usize) {
    let end = chars
        .get(at..)
        .and_then(|rest| rest.iter().position(|c| *c == '\n'))
        .map_or(chars.len(), |offset| at + offset);
    (chars.get(at..end).unwrap_or_default().iter().collect(), end)
}

/// Returns the `psql` backslash command that starts at `at`, and the index after it.
///
/// It ends at the end of its line, or at the next backslash outside a quote,
/// which starts the next command (or is `\\`, and the SQL goes on).
pub(super) fn psql_command(chars: &[char], at: usize) -> (String, usize) {
    let mut i = at + 1;
    let mut quote: Option<char> = None;
    let (stop, end) = loop {
        let Some(&c) = chars.get(i) else {
            break (chars.len(), chars.len());
        };
        if c == '\n' {
            break (i, i);
        }
        match quote {
            Some('\'') if c == '\\' => {
                i += if chars.get(i + 1) == Some(&'\n') {
                    1
                } else {
                    2
                };
                continue;
            }
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\\' => break (i, i),
            None if matches!(c, '\'' | '"' | '`') => quote = Some(c),
            None => {}
        }
        i += 1;
    };
    (
        chars.get(at..stop).unwrap_or_default().iter().collect(),
        end,
    )
}

/// Returns where the tokens go on after a `mysql` command at `at`.
///
/// The command's line ends at `end`. The tokens go on after the first `;`, or
/// at the end of the line. The command is read to the end of its line. What
/// follows a `;` is read as SQL too, so that neither reading hides the other.
pub(super) fn semicolon_or(chars: &[char], at: usize, end: usize) -> usize {
    chars
        .get(at..end)
        .and_then(|text| text.iter().position(|c| *c == ';'))
        .map_or(end, |offset| at + offset)
}

/// Returns whether the word at `at` is a `mysql` command that runs or writes.
///
/// Those commands run a program or write a file. They are `system`, `pager`
/// and `tee`, in any case.
pub(super) fn mysql_command(chars: &[char], at: usize) -> bool {
    let rest = chars.get(at..).unwrap_or_default();
    let len = rest.iter().take_while(|c| is_word_char(**c)).count();
    let word: String = rest.iter().take(len).collect();
    matches!(
        word.to_ascii_lowercase().as_str(),
        "system" | "pager" | "tee"
    ) && rest.get(len).is_none_or(|c| c.is_whitespace() || *c == ';')
}

/// Returns whether only spaces and tabs stand between the start of the line and `at`.
pub(super) fn at_line_start(chars: &[char], at: usize) -> bool {
    let before = chars.get(..at).unwrap_or_default();
    let blank = before
        .iter()
        .rev()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .count();
    blank == before.len() || before.get(before.len() - blank - 1) == Some(&'\n')
}

/// Returns the `sqlcmd` command a line is, as the reader names it:
///
/// - `!!` and `:!!` are `\!`, which runs the rest of the line.
/// - `:out`, `:error` and `:perftrace` are themselves.
///
/// It is `None` for any other line.
pub(super) fn sqlcmd_command(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix(":!!").or_else(|| text.strip_prefix("!!")) {
        return Some(format!("\\!{rest}"));
    }
    let name = text
        .strip_prefix(':')?
        .split(char::is_whitespace)
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(name.as_str(), "out" | "error" | "perftrace").then(|| text.to_string())
}
