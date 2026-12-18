//! The scan of Perl code before its parse (see [`perl`]), behind the `perl` feature.
//!
//! The scanner of ts-parser-perl 2.1.2 (`src/scanner.c`) was read from start
//! to end, for what it asks of the host and what it holds. The scan keeps the
//! code from going past each of these.
//!
//! Perl's lexing depends too much on what the parser expects. A scan with no
//! grammar cannot read where a string, a comment or a document starts. A `/`
//! divides or starts a pattern. A `<` is less than, a glob or a heredoc. So
//! every count here is made on the bytes alone, strings, comments and `=pod`
//! text included. It only ever counts more than the scanner holds. The cost is
//! that code holding more of these than the limits below is not read. Real
//! code seldom does.
//!
//! ## The scanner's state of quotes
//!
//! The scanner keeps its state of quotes in an array. It hands the array to
//! the runtime in a buffer of 1 KB (`TREE_SITTER_SERIALIZATION_BUFFER_SIZE`),
//! after its fixed part: the heredoc queue and the flags. Each quote takes 16
//! bytes.
//!
//! Past 43 quotes open at once, it keeps the first 43. Nested 44 deep,
//! `print qq{@{[ qq{@{[ …` comes back with an error. The scanner reads the
//! closers of the rest as those of the quotes outside them. Its code has one
//! `array_back` with no guard of its own (`lexerstate_is_paired_delimiter`, in
//! the middle of `s{}{}` and `tr[][]`). That call and the `assert`s of
//! `tree_sitter/array.h` then stand on a stack that no longer holds what the
//! grammar thinks it does. No abort was found by 40,000 runs of random noise
//! made of quotes and openers. None is claimed unreachable.
//!
//! A quote is pushed at each of these:
//! - a `'`, a `"` or a backtick;
//! - a `/` that starts a pattern, and a `<` that starts a glob;
//! - the delimiter of `q`, `qq`, `qw`, `qr`, `qx`, `m`, `s`, `tr` and `y`;
//! - in the state of an error, each `'`, `"`, backtick, `/` and `<` with a
//!   closer after it. In that state any token is valid, so the push comes
//!   whether or not a grammar's rule has a place for it.
//!
//! The stack is popped at a closer that the parse may never reach.
//!
//! In a parse with no error, the stack is the nesting of the
//! quotes. A quote is inside another only in what it interpolates:
//! `"@{[ qq{…} ]}"`. But the scan cannot tell where a quote starts and ends
//! without the grammar (see above). And the parse of code with an error may
//! push at every such byte once it recovers, a few tokens before the reader
//! stops it.
//!
//! So the bytes that may push a quote are counted on the whole text. They are
//! held to [`MAX_PERL_QUOTES`], below the 43, with three left for what the
//! recovery pushes.
//!
//! The count leaves out the two quotes of a plain string. It is the one count
//! made of nesting and not of every byte. A plain string's opening quote is a
//! `'`, `"` or backtick with these traits (see [`closer_of`]):
//! - it follows a blank, a comma, `=`, `;` or an opening bracket, so it is no
//!   part of a name or of `$'` or `$"`;
//! - a quote of its kind comes after it on the same line;
//! - between them stands no backslash that is not an escape, no `)`, no `?{`
//!   and no sigil that is not a plain variable.
//!
//! A quote that is a push has that quote as its closer. The scanner pushes at
//! a `'` or a `"` only where the first closer after it reads as one. So the
//! pair pushes and pops.
//!
//! A quote that is no push has something else between the two. It may be in a
//! comment, a pod, a heredoc or a format on that line, the text of a string,
//! or a pattern. Then between the two stands the other quote in the same text,
//! a closer of what holds it, or a middle of a pattern. The interpolation that
//! would put code between them is what the rules above leave out.
//!
//! Each pair is taken whole and apart from another. The bytes between the two
//! are counted as they are, never netted again. So each pair's two quotes are
//! paid for by what is inside its own span. The count never goes below the
//! stack.
//!
//! What is left counted is this:
//! - every quote that cannot be shown to be one of these;
//! - the `/` and `<` that may start a pattern or a glob;
//! - the words `q`, `qq`, `qw`, `qr`, `qx`, `m`, `s`, `tr` and `y`;
//! - the strings that hold `)`, a variable with a subscript or a newline.
//!
//! Real code holds more of these than a one-liner does. A scan that reads
//! where a string starts and ends will lift that.
//!
//! ## The scanner's other state
//!
//! - Its queue of heredocs holds 8. [`MAX_PERL_HEREDOCS`] is one less, and it
//!   counts every `<<` the text holds. A ninth heredoc is written over the
//!   eighth, which reads the heredocs after it as the eighth's body.
//! - A heredoc's word is kept as its length and its first 8 characters. A
//!   longer word is compared by them alone. It ends at a line that merely
//!   starts as it does ([`MAX_HEREDOC_WORD`]).
//! - Its words and lookaheads have fixed buffers: `char word[16]`, `word[8]`,
//!   `nword[9]`, `dw[10]`, `content[256]`, `after[256]`, `buf[256]` and
//!   `rest[512]`. Each is written under a bound of its own: `len < 15`,
//!   `wlen < 7`, `nlen < 8`, `dl < 9`, `clen < sizeof`, and so on. So no text
//!   reaches past one.
//! - It has no other `assert`, `abort` or `exit`. Its only call into the
//!   host's C library is below.
//! - Each loop of the scanner takes a character of the text each time. Or it
//!   reads to the end of the line or of the code, once for each token.
//! - The scans of a quote's closer to the end of the code
//!   (`quote_closer_ahead`) are made once for each byte that starts a quote.
//!   The bound above keeps those bytes few. A heredoc's body is read to its
//!   end once.
//! - A few things the scanner asks of the lexer are not constant time:
//!   `get_column` walks back to the start of the line. The budget on a parse
//!   and `tests/timing.rs` hold what that costs.
//!
//! ## What it asks of the host
//!
//! It asks one thing of the host: `iswspace(c)` at `scanner.c:1036`. It asks
//! where a sigil or an arrow is followed by a blank, in a string, a pattern or
//! a heredoc that interpolates (`"a@ b"`, `"$ x"`, `"-> "`). The parser then
//! offers `TOKEN_NO_INTERP_EXTRA_ZW`.
//!
//! Past ASCII the libraries disagree about what is a space. So the same string
//! would be cut in two places on two hosts. The C locales of glibc and Apple
//! class no other character as one. musl's and Microsoft's class Unicode's, each by
//! its own table. Microsoft's reads a character past U+FFFF by its low 16 bits.
//! The scanner reads every other class of a character by its own tables
//! (`tsp_unicode.h`), the same on every host.
//!
//! The scan counts the controls U+001C to U+001F and a blank past ASCII (see
//! [`super::host_chars_javascript::blank`]) anywhere in the code. It cannot
//! tell the text of a string from code (see above). So code that holds any of
//! them is not read.
//!
//! ## Pod and data
//!
//! Pod and the text after `__END__` and `__DATA__` are text to the scanner. It
//! calls nothing and keeps nothing while it reads them. The counts above take
//! them in, as every byte of the code. Nothing here is read differently in
//! them.

use super::host_chars_javascript::blank;
use super::{raw_depth, CommentStyle, Scanned};

/// The most bytes in read code that may push a quote on the scanner's stack.
///
/// The module's page above tells which bytes these are. The limit is well
/// below the 43 quotes the scanner keeps. Real Perl one-liners and short
/// scripts hold a few dozen at most.
pub(crate) const MAX_PERL_QUOTES: usize = 40;

/// The most `<<` the code may hold before it is not read.
///
/// The scanner's queue holds 8 heredocs, and each starts at a `<<`.
pub(crate) const MAX_PERL_HEREDOCS: usize = 7;

/// The longest word a heredoc may end at before the code is not read.
///
/// It is counted in characters. The scanner keeps the first 8 characters of
/// the word, and its length.
pub(crate) const MAX_HEREDOC_WORD: usize = 8;

/// What the raw text of Perl code shows past what the grammar's scanner holds.
///
/// It is read with no context at all. So no reading of where a string, a
/// comment or a heredoc starts and ends can hide it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PerlRaw {
    /// More bytes that may push a quote than [`MAX_PERL_QUOTES`].
    Quotes,
    /// More `<<` than [`MAX_PERL_HEREDOCS`].
    Heredocs,
    /// A `<<` followed by a word longer than [`MAX_HEREDOC_WORD`], quoted
    /// or not.
    HeredocWord,
}

/// Whether `byte` may be part of a name.
///
/// Such a byte is an ASCII letter or digit, `_`, or a byte of a character past
/// ASCII. The scanner's tables may class such a character as a letter.
fn name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// Whether `byte` is the first of the bytes of a character.
fn starts_char(byte: u8) -> bool {
    byte & 0xc0 != 0x80
}

/// The words that start a quote-like operator.
const QUOTE_WORDS: [&[u8]; 9] = [b"q", b"qq", b"qw", b"qr", b"qx", b"m", b"s", b"tr", b"y"];

/// Returns how many characters are in the heredoc word a `<<` at `at` starts.
///
/// It counts as many as the scanner may read into the word:
/// - an unquoted word is the run of name bytes, after the `~` and the `\` it
///   may start with;
/// - a quoted word is the run to the same quote.
///
/// A quoted word that a line's end or the code's end cuts has no end on its
/// line. Perl reads that as an error, and the grammar as a word with a line's
/// end in it. So such a word has more characters than any word may.
fn heredoc_word(text: &[u8], at: usize) -> usize {
    let mut start = at + 2;
    if text.get(start) == Some(&b'~') {
        start += 1;
    }
    if text.get(start) == Some(&b'\\') {
        start += 1;
    }
    // The scanner skips white space before a quote.
    while text
        .get(start)
        .is_some_and(|&byte| matches!(byte, b'\t'..=b'\r' | b' '))
    {
        start += 1;
    }
    let rest = text.get(start..).unwrap_or_default();
    match rest.first() {
        Some(&quote @ (b'\'' | b'"' | b'`')) => {
            let word = rest[1..]
                .iter()
                .take_while(|&&byte| byte != quote && byte != b'\n')
                .count();
            match rest.get(1 + word) {
                Some(&byte) if byte == quote => rest[1..=word]
                    .iter()
                    .filter(|&&byte| starts_char(byte))
                    .count(),
                _ => usize::MAX,
            }
        }
        _ => rest
            .iter()
            .take_while(|&&byte| name_byte(byte))
            .filter(|&&byte| starts_char(byte))
            .count(),
    }
}

/// Whether a string's opening quote after `before` starts a string in code.
///
/// Then it is no part of a name or of a variable: `$'`, `$"`, `Foo'bar`,
/// `m'x'`, `<<'EOT'`. The quote may follow a blank, an opening bracket, a comma
/// or an operator that stands before a term.
fn opens_a_term(before: Option<&u8>) -> bool {
    before.is_none_or(|&byte| byte.is_ascii_whitespace() || b"(,=;{[.?!>|".contains(&byte))
}

/// The most bytes a quote may look ahead for its closer.
///
/// This happens when the scan nets the two quotes out (see [`closer_of`]).
const MAX_PAIR: usize = 256;

/// Returns where the plain string that the quote `text[at]` opens ends.
///
/// The quote is `'`, `"` or a backtick. The string's end is known when its two
/// quotes may be left out of the count (see the module's page above). It is
/// the first quote of its kind after the opening one, on the same line, that
/// no backslash escapes. Nothing between them may start Perl code inside the
/// string, or end what is no string.
///
/// So between them there is none of these:
/// - a newline;
/// - a `)`, which ends the raw text of an attribute's value;
/// - a `?{`, which is code in a pattern;
/// - a sigil not followed by the plain name of a variable (`$name`, `@name`,
///   `$1`, `$_`, `$!`, `$@`);
/// - such a name followed by a `{`, `[` or `-`. So `"$h{x}"`, `"$a[0]"`,
///   `"$r->[0]"` and `"@{[ … ]}"` are code.
fn closer_of(text: &[u8], at: usize) -> Option<usize> {
    if !opens_a_term(at.checked_sub(1).and_then(|before| text.get(before))) {
        return None;
    }
    let quote = text[at];
    let mut next = at + 1;
    let limit = (at + MAX_PAIR).min(text.len());
    while next < limit {
        let byte = text[next];
        match byte {
            _ if byte == quote => return Some(next),
            b'\\' => next += 1,
            b'\n' | b'\r' | b')' => return None,
            b'?' if text.get(next + 1) == Some(&b'{') => return None,
            b'$' | b'@' => {
                let name_start = next + 1;
                let first = text.get(name_start).copied().unwrap_or(b' ');
                if first.is_ascii_alphanumeric() || first == b'_' {
                    let length = text[name_start..]
                        .iter()
                        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                        .count();
                    next = name_start + length - 1;
                    if matches!(text.get(next + 1), Some(b'{' | b'[' | b'-' | b':' | b'\'')) {
                        return None;
                    }
                } else if byte == b'$' && matches!(first, b'!' | b'@' | b'&') {
                    next = name_start;
                    if matches!(text.get(next + 1), Some(b'{' | b'[' | b'-')) {
                        return None;
                    }
                } else {
                    return None;
                }
            }
            _ => {}
        }
        next += 1;
    }
    None
}

/// Returns the first [`PerlRaw`] the raw `text` shows, if any.
pub(crate) fn perl_raw(text: &[u8]) -> Option<PerlRaw> {
    let mut quotes = 0;
    let mut heredocs = 0;
    // Where the string whose quotes are left out of the count ends, and
    // where its closer is.
    let mut netted_to = 0;
    let mut closer = None;
    for (at, &byte) in text.iter().enumerate() {
        match byte {
            b'\'' | b'"' | b'`' => {
                if closer == Some(at) {
                    closer = None;
                } else if at >= netted_to {
                    if let Some(end) = closer_of(text, at) {
                        netted_to = end + 1;
                        closer = Some(end);
                    } else {
                        quotes += 1;
                    }
                } else {
                    quotes += 1;
                }
            }
            b'/' => quotes += 1,
            b'<' => {
                quotes += 1;
                if text.get(at + 1) == Some(&b'<') {
                    heredocs += 1;
                    if heredocs > MAX_PERL_HEREDOCS {
                        return Some(PerlRaw::Heredocs);
                    }
                    if heredoc_word(text, at) > MAX_HEREDOC_WORD {
                        return Some(PerlRaw::HeredocWord);
                    }
                }
            }
            // A word that starts a quote-like operator, at its start.
            b'a'..=b'z' if at == 0 || !name_byte(text[at - 1]) => {
                let length = text[at..]
                    .iter()
                    .take_while(|&&byte| name_byte(byte))
                    .count();
                if QUOTE_WORDS.contains(&&text[at..at + length]) {
                    quotes += 1;
                }
            }
            _ => {}
        }
        if quotes > MAX_PERL_QUOTES {
            return Some(PerlRaw::Quotes);
        }
    }
    None
}

/// Returns how many characters of `code` the scanner may ask the C library about.
///
/// It asks the host's C library whether they are a space. They are every
/// blank past ASCII and every control U+001C to U+001F, counted on the whole
/// text (see the module's page above).
fn classed(code: &str) -> usize {
    code.chars().filter(|&c| blank(c)).count()
}

/// Returns why the scan refuses Perl `code`, in words, when it does.
///
/// It names the refusals for what the grammar's scanner holds, or reads by the
/// host's C library. It does not name a refusal for the depth of the code's
/// openers, which the budget tells.
pub(crate) fn perl_refusal(code: &str) -> Option<&'static str> {
    // Code the reader does not read for its length is not scanned.
    if code.len() > crate::parse_budget::longest() {
        return Some("is longer than the reader reads");
    }
    if let Some(raw) = perl_raw(code.as_bytes()) {
        return Some(match raw {
            PerlRaw::HeredocWord => "has a heredoc word the grammar cannot hold",
            PerlRaw::Quotes | PerlRaw::Heredocs => "has more than the grammar's scanner holds",
        });
    }
    (classed(code) > 0).then_some("holds a character that some systems read as a space")
}

/// Returns what a scan of Perl `code` finds.
///
/// - Its depth is counted on the bytes alone. Every opener counts. A closer
///   closes one only where nothing between could start or end a string, a
///   pattern or a comment (see [`super::raw_depth`]).
/// - Its marks are the limits of the grammar's scanner it goes past (see
///   [`PerlRaw`]).
/// - It also counts the characters the scanner may ask the host about (see the
///   module's page above).
pub(crate) fn perl(code: &str) -> Scanned {
    let text = code.as_bytes();
    let depth = raw_depth(text, &[], CommentStyle::Slashes);
    Scanned {
        depth,
        marks: usize::from(perl_raw(text).is_some()),
        raw_depth: depth,
        classed: classed(code),
        ..Scanned::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(code: &str) -> Option<PerlRaw> {
        perl_raw(code.as_bytes())
    }

    #[test]
    fn quotes_are_counted_by_the_bytes_that_may_push_one() {
        // A quote that follows a name is no start of a plain string.
        for quote in ["'", "\"", "`", "/"] {
            let at_most = format!("x{quote}").repeat(MAX_PERL_QUOTES);
            let more = format!("x{quote}").repeat(MAX_PERL_QUOTES + 1);
            assert_eq!(raw(&at_most), None, "{quote}");
            assert_eq!(raw(&more), Some(PerlRaw::Quotes), "{quote}");
        }
        assert_eq!(
            raw(&"< ".repeat(MAX_PERL_QUOTES + 1)),
            Some(PerlRaw::Quotes)
        );
        assert_eq!(raw(&"< ".repeat(MAX_PERL_QUOTES)), None);
    }

    #[test]
    fn the_two_quotes_of_a_plain_string_are_left_out_of_the_count() {
        for string in [
            "'a'",
            "\"a b\"",
            "`ls`",
            "\"Hello, $name\\n\"",
            "\"$1 $_ $! $@ @list\"",
            "\"\"",
        ] {
            let code = format!("print {string};").repeat(100);
            assert_eq!(raw(&code), None, "{string}");
        }
        let code = "print 'a', \"b\", `c`;".repeat(100);
        assert_eq!(raw(&code), None);
    }

    #[test]
    fn a_quote_that_may_not_be_a_plain_string_is_counted() {
        for string in [
            // Not at the start of a term: a variable, a name, a quote-like word.
            "$'a'",
            "$\"a\"",
            "x'a'",
            "q'a'",
            // Code or a closer of what holds it inside.
            "\"a)b\"",
            "\"$h{x}\"",
            "\"$a[0]\"",
            "\"$r->[0]\"",
            "\"@{[ 1 ]}\"",
            "\"${x}\"",
            "\"$$\"",
            "\"(?{ 1 })\"",
            "\"$x::y\"",
            "'a\nb'",
        ] {
            let code = format!("print {string};").repeat(MAX_PERL_QUOTES);
            assert_eq!(raw(&code), Some(PerlRaw::Quotes), "{string}");
        }
    }

    #[test]
    fn a_string_that_holds_quotes_of_another_kind_counts_them() {
        // The quotes inside are not netted again: only what stands outside.
        let code = "print \"it's a 'b'\";".repeat(10);
        assert_eq!(raw(&code), None);
        let code = "print \"it's a 'b'\";".repeat(11);
        assert_eq!(raw(&code), Some(PerlRaw::Quotes));
    }

    #[test]
    fn a_quote_like_word_counts_as_a_whole_word_only() {
        for word in ["q", "qq", "qw", "qr", "qx", "m", "s", "tr", "y"] {
            let at_most = format!("{word} ").repeat(MAX_PERL_QUOTES);
            let more = format!("{word} ").repeat(MAX_PERL_QUOTES + 1);
            assert_eq!(raw(&at_most), None, "{word}");
            assert_eq!(raw(&more), Some(PerlRaw::Quotes), "{word}");
        }
        assert_eq!(raw(&"sq ".repeat(100)), None);
        assert_eq!(raw(&"_s ".repeat(100)), None);
        assert_eq!(raw(&"s1 ".repeat(100)), None);
        assert_eq!(raw(&"\u{e9}s ".repeat(100)), None);
        assert_eq!(raw(&"x ".repeat(100)), None);
    }

    #[test]
    fn heredocs_are_counted_by_their_start() {
        assert_eq!(raw(&"<<A\n".repeat(MAX_PERL_HEREDOCS)), None);
        // The `<<` of a shift counts, as does each of a run of them.
        assert_eq!(
            raw("<<A\n<<A\n<<A\n<<A\n<<A\n<<A\n<<A\n<<A\n"),
            Some(PerlRaw::Heredocs)
        );
        assert_eq!(raw("<<<<<<<<<"), Some(PerlRaw::Heredocs));
    }

    #[test]
    fn a_heredoc_word_is_held_to_the_characters_the_scanner_keeps() {
        let word = "A".repeat(MAX_HEREDOC_WORD);
        assert_eq!(raw(&format!("<<{word}\n")), None);
        assert_eq!(raw(&format!("<<~{word}\n")), None);
        assert_eq!(raw(&format!("<<\\{word}\n")), None);
        assert_eq!(raw(&format!("<<'{word}'\n")), None);
        assert_eq!(raw(&format!("<< \"{word}\"\n")), None);
        let long = format!("{word}A");
        assert_eq!(raw(&format!("<<{long}\n")), Some(PerlRaw::HeredocWord));
        assert_eq!(raw(&format!("<<~{long}\n")), Some(PerlRaw::HeredocWord));
        assert_eq!(raw(&format!("<<\\{long}\n")), Some(PerlRaw::HeredocWord));
        assert_eq!(raw(&format!("<<'{long}'\n")), Some(PerlRaw::HeredocWord));
        assert_eq!(raw(&format!("<< \"{long}\"\n")), Some(PerlRaw::HeredocWord));
        assert_eq!(raw(&format!("<<~ `{long}`\n")), Some(PerlRaw::HeredocWord));
        // A quoted word that its line's end or the code's end cuts is none.
        assert_eq!(raw(&format!("<<'{long}\n")), Some(PerlRaw::HeredocWord));
        assert_eq!(raw("<<'a\nb'\n"), Some(PerlRaw::HeredocWord));
        assert_eq!(raw("<<'a"), Some(PerlRaw::HeredocWord));
        assert_eq!(raw("<<'a'"), None);
        // The characters count, not the bytes.
        assert_eq!(raw(&format!("<<{}\n", "\u{e9}".repeat(8))), None);
        assert_eq!(
            raw(&format!("<<{}\n", "\u{e9}".repeat(9))),
            Some(PerlRaw::HeredocWord)
        );
        // A quoted word may hold what an unquoted one may not.
        assert_eq!(raw("<<'a b c d'\n"), None);
        assert_eq!(raw("<<'a b c d e f'\n"), Some(PerlRaw::HeredocWord));
    }

    #[test]
    fn a_blank_past_ascii_is_a_character_the_host_may_class() {
        for blank in [
            "\u{85}",
            "\u{a0}",
            "\u{2028}",
            "\u{3000}",
            "\u{1c}",
            "\u{1f}",
            "\u{10020}",
        ] {
            assert_eq!(
                perl(&format!("print \"a@{blank}b\"")).classed,
                1,
                "{blank:?}"
            );
        }
        for plain in [" ", "\t", "\n", "\u{e9}", "\u{1f389}", "\u{200b}x"] {
            let found = perl(&format!("print \"a{plain}b\"")).classed;
            assert_eq!(found, usize::from(plain == "\u{200b}x"), "{plain:?}");
        }
    }

    #[test]
    fn the_depth_counts_the_openers_no_closer_is_sure_to_close() {
        assert_eq!(perl("f(a, [b], {c})").depth, 2);
        assert_eq!(perl("(((").depth, 3);
        // A closer inside a string does not close what stands outside it.
        assert_eq!(perl("{ '}' { '}' { '}'").depth, 3);
        assert_eq!(perl("{ $x }").depth, 1);
    }

    #[test]
    fn a_refusal_says_why() {
        assert_eq!(perl_refusal("print 1"), None);
        assert_eq!(
            perl_refusal("print 'a\u{a0}b'"),
            Some("holds a character that some systems read as a space")
        );
        assert_eq!(
            perl_refusal(&"x'".repeat(MAX_PERL_QUOTES + 1)),
            Some("has more than the grammar's scanner holds")
        );
        assert_eq!(
            perl_refusal("<<ABCDEFGHI"),
            Some("has a heredoc word the grammar cannot hold")
        );
    }
}
