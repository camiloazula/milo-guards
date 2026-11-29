//! Which code parses whole: the grammar reads it with no error. The cases
//! of each language are in `tests/cases/parses.cases`.

mod common;

#[test]
fn code_parses_when_its_grammar_reads_it_with_no_error() {
    common::cases::check("parses");
}

/// A character of each length that a C library may class as a space, a
/// letter, a digit or none, and ones whose low 16 bits are a space to
/// Microsoft's library (U+13000 for U+3000).
const CHARACTERS: &[&str] = &[
    "\u{85}",
    "\u{a0}",
    "\u{e9}",
    "\u{1680}",
    "\u{2003}",
    "\u{2028}",
    "\u{200b}",
    "\u{3000}",
    "\u{663}",
    "\u{65e5}",
    "\u{2026}",
    "\u{feff}",
    "\u{13000}",
    "\u{1d7d8}",
    "\u{1f389}",
];

#[test]
fn javascript_is_read_the_same_whatever_character_a_library_may_class() {
    use milo_guards_code::{parses, refusal, Language::JavaScript};
    // Where the scanner may ask, every character gives the code that is not
    // read; where it holds text, every one gives the code that is.
    let places = [
        ("x = 1;{c}y = 2", false),
        ("f(a){c}", false),
        ("`${x{c}}`", false),
        ("a{c}\nb", false),
        ("x = a / b; '{c}'", true),
        ("f(a) / b; '{c}'", false),
        ("'{c}'", true),
        ("\"a{c}b\"", true),
        ("`a{c}b ${1}`", true),
        ("x = /a{c}b/.test(y)", true),
        ("x // {c}\ny", true),
        ("x /* {c} */ + y", true),
    ];
    for (place, read) in places {
        for character in CHARACTERS {
            // A line break ends a comment of a line, and what follows is code.
            if place.starts_with("x //") && *character == "\u{2028}" {
                continue;
            }
            let code = place.replace("{c}", character);
            assert_eq!(parses(JavaScript, &code), read, "{code:?}");
            assert_eq!(refusal(JavaScript, &code).is_none(), read, "{code:?}");
        }
    }
}
