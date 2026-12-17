//! Perl that the grammar scanner cannot hold is not read.

use milo_guards_code::testing;
use milo_guards_code::Language::Perl;

use crate::common::shown;

use super::errors::not_parsed;
use super::ruby::within_len;

#[test]
pub(super) fn perl_past_what_ts_parser_perl_s_scanner_holds_is_not_read() {
    // What ts-parser-perl's scanner holds, and how the scan keeps code within
    // it.
    //
    // The scanner keeps a state of 1 KB. It holds:
    // - the quotes open at once, 43 of them; past them its stack keeps the
    //   outer ones and reads the closers of the rest as theirs;
    // - a queue of 8 heredocs;
    // - a heredoc's word, as its length and its first 8 characters.
    //
    // The scan counts, on the bytes alone, what may push a quote, each `<<`,
    // and a word's length. Past its bounds, the code is not read, before it is
    // parsed, whatever the code around them. At them, it is parsed and read.
    //
    // The two quotes of a plain string are left out of the count (see
    // `scan::perl`). So a string that holds a `)` stands for the ones that are
    // counted.
    let delete = "\nunlink('/home/me');\n";
    // Each `"` that is no plain string may push a quote: with the two of
    // `unlink('/home/me')` left out, up to 40 of them are held.
    let quotes = |n: usize| format!("print {};{delete}", vec!["\"a)\""; n / 2].join(", "));
    // A word of `n` characters.
    let word = |n: usize| {
        let word = "A".repeat(n);
        format!("print <<~{word};\n  a\n{word}{delete}")
    };
    let quoted = |word: &str| format!("print <<~\"{word}\";\n  a\n{word}{delete}");
    let heredocs = |n: usize| {
        format!(
            "print({});\n{}{delete}",
            vec!["<<A"; n].join(", "),
            "a\nA\n".repeat(n)
        )
    };
    for (at, within, past) in [
        ("quotes", quotes(38), quotes(42)),
        ("a heredoc's word", word(8), word(9)),
        ("heredocs", heredocs(7), heredocs(8)),
    ] {
        let (reading, work) = testing::read(Perl, &within);
        within_len(&within, work, at);
        assert_eq!(shown(&reading.acts), "remove /home/me", "{at}");
        assert!(!work.stopped && work.handed > 0, "{at}: {work:?}");
        assert_eq!(work.marks, 0, "{at}: {work:?}");
        assert!(milo_guards_code::parses(Perl, &within), "{at}");
        let work = not_parsed(Perl, &past, at);
        assert!(work.marks > 0, "{at}: {work:?}");
        assert!(!milo_guards_code::parses(Perl, &past), "{at}");
    }
    for (at, code) in [
        ("a quoted word past the scanner's", quoted(&"B".repeat(300))),
        ("a long word", word(300)),
        ("a quoted word of characters", quoted(&"\u{e9}".repeat(9))),
        (
            "a quoted word a line's end cuts",
            format!("print <<\"A\nA\"\nA{delete}"),
        ),
    ] {
        let work = not_parsed(Perl, &code, at);
        assert!(work.marks > 0, "{at}: {work:?}");
    }
}

#[test]
pub(super) fn perl_that_holds_a_blank_the_libraries_class_differently_is_not_read() {
    // A blank past ASCII is not read, and any other character past ASCII is.
    //
    // The scanner asks the host's C library (`iswspace`) about the character
    // after a sigil or an arrow in a string that interpolates. The libraries
    // disagree past ASCII. So the same string would be cut in two places on two
    // hosts. The scan cannot tell a string from code, so it refuses such a
    // blank anywhere.
    let delete = "\nunlink('/home/me');\n";
    for blank in [
        "\u{85}",
        "\u{a0}",
        "\u{1680}",
        "\u{2000}",
        "\u{2028}",
        "\u{202f}",
        "\u{205f}",
        "\u{3000}",
        "\u{180e}",
        "\u{200b}",
        "\u{feff}",
        "\u{1c}",
        "\u{1f}",
        "\u{10020}",
    ] {
        for code in [
            format!("print \"a@{blank}b\";{delete}"),
            format!("print \"$x->{blank}\";{delete}"),
            format!("print 1;{blank}print 2;{delete}"),
            format!("# {blank}{delete}"),
        ] {
            let at = format!("{blank:?} in {code:?}");
            not_parsed(Perl, &code, &at);
            assert_eq!(
                milo_guards_code::refusal(Perl, &code),
                Some("holds a character that some systems read as a space"),
                "{at}"
            );
        }
    }
    for plain in ["\u{e9}", "\u{3b1}", "\u{1f389}", "\u{4e2d}", "\t", "\u{b}"] {
        let code = format!("print \"a@{plain}b\";{delete}");
        let (reading, work) = testing::read(Perl, &code);
        assert_eq!(shown(&reading.acts), "remove /home/me", "{plain:?}");
        assert!(!work.stopped, "{plain:?}: {work:?}");
        assert_eq!(milo_guards_code::refusal(Perl, &code), None, "{plain:?}");
    }
}
