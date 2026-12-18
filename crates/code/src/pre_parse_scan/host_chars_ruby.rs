//! Where Ruby holds a character its grammar's scanner reads by the host's C library.
//!
//! The scan of [`super::ruby()`] counts these characters.
//!
//! tree-sitter-ruby's scanner asks the C library what a character is:
//! - a space (`iswspace`);
//! - a letter (`iswalpha`, `iswupper`, `iswlower`);
//! - a letter or a digit (`iswalnum`);
//! - a digit (`iswdigit`).
//!
//! The libraries disagree past ASCII. glibc's and Apple's C locale class no
//! other character. musl's and Microsoft's class Unicode's, each by its own
//! table. Microsoft's reads a character past U+FFFF by its low 16 bits. The
//! same code could then be read one way on one host and another way on the
//! next. So code that holds a character past ASCII where the scanner asks of
//! it is not read.
//!
//! The places it asks, in `src/scanner.c` of tree-sitter-ruby 0.23.1, are
//! these:
//! - In code, after a `\`, and after a `&`, a `*` and a `**`, it asks whether
//!   the character is a space (`scan_whitespace` and the operators). See
//!   [`in_code`].
//! - In code, after a `-`, it asks whether the character is a digit. See
//!   [`in_code`].
//! - In code, after `<<`, `<<-` and `<<~`, it asks whether the unquoted word
//!   of a heredoc starts with a letter, a digit or `_`. It goes on for as long
//!   as it does. See [`in_code`].
//! - In code, at the start of a word, it asks whether the character is a
//!   letter or an upper case one. Through the word it asks whether each is a
//!   letter or a digit. So it sees whether a `:` or a `!` follows: a hash key
//!   `é:`, a method's name `é!`. See [`word`].
//! - In a literal that reads `#{…}`, after `#$`, `#$-`, `#@` and `#@@`, it asks
//!   whether the character is a letter, a digit or a name's. That is a
//!   variable interpolated, `"#$é"`. See [`interpolated`]. Such a literal is a
//!   string, a symbol, a regular expression, a command string, a `%` literal
//!   or a heredoc.
//! - In a `%w`, `%W`, `%i` or `%I` literal, it asks whether a character is a
//!   space, which cuts a word. See [`blank_at`].
//! - Right after the end of a regular expression, it asks whether a character
//!   is a lower case letter, which is a flag. See [`after_regex`].
//!
//! A character past ASCII anywhere else is read as its ASCII twin is, whatever
//! the host. That covers a string's text, a comment, a name not followed by `:`
//! or `!`, and a `%` literal's delimiter. The scanner reads such a delimiter as
//! one it does not know. Where the scan cannot tell what the text is, every
//! character past ASCII counts (see [`super::ruby()`]).

use super::host_chars_javascript::blank;

/// Whether the character at `at` in `code` is a space or a blank past ASCII.
///
/// The blank is one that some C library reads as a space (see [`blank`]). `at`
/// follows an ASCII byte or a character, so it is where one starts.
pub(super) fn blank_at(code: &str, at: usize) -> bool {
    code.get(at..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(blank)
}

/// Whether the byte at `at` of `text` is one of a character past ASCII.
fn past_ascii(text: &[u8], at: usize) -> bool {
    text.get(at).is_some_and(|&byte| byte >= 0x80)
}

/// Returns how many characters past ASCII the scanner asks about at `at`, in code.
///
/// It asks right after each of these:
/// - a `\`, and past a `\r` there too;
/// - a `&` or a `*`: whether it is a blank;
/// - a `-`: any, as a digit may be one;
/// - a `<<`, `<<-` or `<<~`: any, the word of a heredoc.
pub(super) fn in_code(code: &str, at: usize) -> usize {
    let text = code.as_bytes();
    let asked = match text.get(at) {
        Some(b'\\') => {
            let after = at + 1 + usize::from(text.get(at + 1) == Some(&b'\r'));
            blank_at(code, after)
        }
        Some(b'&' | b'*') => blank_at(code, at + 1),
        Some(b'-') => past_ascii(text, at + 1),
        Some(b'<') if text.get(at + 1) == Some(&b'<') => {
            let start = at + 2 + usize::from(matches!(text.get(at + 2), Some(b'-' | b'~')));
            past_ascii(text, start)
        }
        _ => false,
    };
    usize::from(asked)
}

/// Returns how many characters past ASCII the scanner asks about at a `#` at `at`.
///
/// The `#` is in a literal that reads `#{…}`. The scanner asks after `#$`,
/// `#$-`, `#@` and `#@@`.
pub(super) fn interpolated(text: &[u8], at: usize) -> usize {
    let asked = match text.get(at + 1) {
        Some(b'$') => {
            let start = at + 2 + usize::from(text.get(at + 2) == Some(&b'-'));
            past_ascii(text, start)
        }
        Some(b'@') => {
            let start = at + 2 + usize::from(text.get(at + 2) == Some(&b'@'));
            past_ascii(text, start)
        }
        _ => false,
    };
    usize::from(asked)
}

/// Returns how many characters past ASCII the scanner asks about after a regex.
///
/// The regular expression ends before `at`. The scanner asks of the first
/// character past its flags (`/a/i`) whether it is a lower case letter.
pub(super) fn after_regex(text: &[u8], at: usize) -> usize {
    let flags = text
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|byte| byte.is_ascii_lowercase())
        .count();
    usize::from(past_ascii(text, at + flags))
}

/// Returns where the line that holds `at` ends, and whether it ends with `word`.
///
/// The line ends at its line feed or carriage return, or at the end of the
/// text. The text read is from `at` to there, less the spaces and tabs that end
/// it. The grammar reads a heredoc's end again after a variable a `#$` or a
/// `#@` interpolates. There the heredoc ends only if the line ends with `word`.
pub(super) fn line_ends_with(text: &[u8], at: usize, word: &[u8]) -> (usize, bool) {
    let rest = text.get(at..).unwrap_or_default();
    let length = rest
        .iter()
        .position(|&byte| byte == b'\n' || byte == b'\r')
        .unwrap_or(rest.len());
    let line = &rest[..length];
    let trimmed = line
        .iter()
        .rposition(|&byte| !matches!(byte, b' ' | b'\t'))
        .map_or(&line[..0], |last| &line[..=last]);
    (at + length, trimmed.ends_with(word))
}

/// Returns how many characters past ASCII the scanner asks about in a word.
///
/// The word is `text` from `start` to `end`. The scanner asks whether a `:` or
/// a `!` follows the word as it reads it. It reads the word as far as its C
/// library classes the characters as letters and digits.
///
/// One word may have two readings only when it holds a character past ASCII.
/// It must also end at a `:` (not a `::`) or a `!` (not a `!=`).
pub(super) fn word(text: &[u8], start: usize, end: usize) -> usize {
    let holds = text
        .get(start..end)
        .unwrap_or_default()
        .iter()
        .any(|&byte| byte >= 0x80);
    let ends = match text.get(end) {
        Some(b':') => text.get(end + 1) != Some(&b':'),
        Some(b'!') => text.get(end + 1) != Some(&b'='),
        _ => false,
    };
    usize::from(holds && ends)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_asks_of_a_blank_after_a_backslash_an_ampersand_and_a_star() {
        assert_eq!(in_code("\\\u{3000}", 0), 1);
        assert_eq!(in_code("\\\r\u{3000}", 0), 1);
        assert_eq!(in_code("&\u{a0}", 0), 1);
        assert_eq!(in_code("*\u{2028}", 0), 1);
        assert_eq!(in_code("**\u{3000}", 1), 1);
        // A letter is no space on any host.
        assert_eq!(in_code("\\\u{e9}", 0), 0);
        assert_eq!(in_code("&\u{e9}", 0), 0);
        assert_eq!(in_code("*\u{e9}", 0), 0);
        assert_eq!(in_code("*\u{1f389}", 0), 0);
        // A character past U+FFFF whose low 16 bits are a space is one to
        // Microsoft's library.
        assert_eq!(in_code("&\u{10020}", 0), 1);
    }

    #[test]
    fn code_asks_of_any_character_after_a_minus_and_a_heredoc_start() {
        assert_eq!(in_code("-\u{e9}", 0), 1);
        assert_eq!(in_code("-\u{663}", 0), 1);
        assert_eq!(in_code("<<\u{e9}", 0), 1);
        assert_eq!(in_code("<<-\u{e9}", 0), 1);
        assert_eq!(in_code("<<~\u{e9}", 0), 1);
        assert_eq!(in_code("<<~'\u{e9}'", 0), 0);
        assert_eq!(in_code("<<\"\u{e9}\"", 0), 0);
        assert_eq!(in_code("<\u{e9}", 0), 0);
        assert_eq!(in_code("<<A", 0), 0);
        assert_eq!(in_code("-a", 0), 0);
        assert_eq!(in_code("a\u{e9}", 0), 0);
    }

    #[test]
    fn a_short_interpolation_asks_of_the_character_after_its_sigil() {
        let asked = |text: &str| interpolated(text.as_bytes(), 0);
        assert_eq!(asked("#$\u{e9}"), 1);
        assert_eq!(asked("#$-\u{e9}"), 1);
        assert_eq!(asked("#@\u{e9}"), 1);
        assert_eq!(asked("#@@\u{e9}"), 1);
        assert_eq!(asked("#$a\u{e9}"), 0);
        assert_eq!(asked("#@a\u{e9}"), 0);
        assert_eq!(asked("#\u{e9}"), 0);
        assert_eq!(asked("#{\u{e9}"), 0);
        assert_eq!(asked("#$"), 0);
        assert_eq!(asked("#@@"), 0);
        assert_eq!(asked("#$-"), 0);
        assert_eq!(interpolated(b"a#@\xc3\xa9", 1), 1);
    }

    #[test]
    fn a_regular_expression_asks_of_the_character_after_its_flags() {
        let asked = |text: &str, at: usize| after_regex(text.as_bytes(), at);
        assert_eq!(asked("/a/\u{e9}", 3), 1);
        assert_eq!(asked("/a/im\u{e9}", 3), 1);
        assert_eq!(asked("/a/ \u{e9}", 3), 0);
        assert_eq!(asked("/a/I\u{e9}", 3), 0);
        assert_eq!(asked("/a/", 3), 0);
        assert_eq!(asked("/a/i", 4), 0);
        assert_eq!(asked("/a/", 9), 0);
    }

    #[test]
    fn a_word_with_a_character_past_ascii_asks_where_a_colon_or_a_bang_ends_it() {
        let asked = |text: &str| word(text.as_bytes(), 0, text.find([':', '!']).unwrap_or(0));
        assert_eq!(asked("caf\u{e9}: 1"), 1);
        assert_eq!(asked("caf\u{e9}:1"), 1);
        assert_eq!(asked("\u{e9}!"), 1);
        assert_eq!(asked("a\u{e9}b!x"), 1);
        assert_eq!(asked("caf\u{e9}::A"), 0);
        assert_eq!(asked("caf\u{e9}!= 1"), 0);
        assert_eq!(asked("cafe: 1"), 0);
        assert_eq!(asked("cafe!"), 0);
        assert_eq!(word("caf\u{e9}?".as_bytes(), 0, 5), 0);
        assert_eq!(word("caf\u{e9}".as_bytes(), 0, 5), 0);
        assert_eq!(word("caf\u{e9} :".as_bytes(), 0, 5), 0);
        assert_eq!(word(b"a:", 5, 9), 0);
    }
}
