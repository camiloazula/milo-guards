//! Which code parses whole: the grammar reads it with no error. The cases
//! of each language are in `tests/cases/parses.cases`.

mod common;

#[test]
fn code_parses_when_its_grammar_reads_it_with_no_error() {
    common::cases::check("parses");
}

/// A character past ASCII that a C library may read as a space or a blank,
/// with ones whose low 16 bits are one (U+13000 for U+3000, U+10020 for a
/// space, to Microsoft's library).
const BLANKS: &[&str] = &[
    "\u{85}",
    "\u{a0}",
    "\u{1680}",
    "\u{2003}",
    "\u{2028}",
    "\u{200b}",
    "\u{2060}",
    "\u{3000}",
    "\u{feff}",
    "\u{13000}",
    "\u{10009}",
    "\u{1000d}",
    "\u{10020}",
];

/// Letters, digits, names of another script, symbols and emoji.
const OTHERS: &[&str] = &[
    "\u{e9}",
    "\u{663}",
    "\u{65e5}",
    "\u{2026}",
    "\u{1d7d8}",
    "\u{1f389}",
    "\u{1f000}",
];

/// Where a character stands in each code below, and whether the code is read
/// when it is a blank there.
const PLACES: [(&str, bool); 12] = [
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

#[test]
fn javascript_is_read_the_same_whatever_blank_a_library_may_class() {
    use milo_guards_code::{parses, refusal, Language::JavaScript};
    // Where the scanner may ask, every blank gives the code that is not
    // read; where it holds text, every one gives the code that is.
    for (place, read) in PLACES {
        for character in BLANKS {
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

#[test]
fn any_other_character_is_read_as_its_ascii_twin_is() {
    use milo_guards_code::{parses, refusal, Language::JavaScript};
    for (place, _) in PLACES {
        let twin = parses(JavaScript, &place.replace("{c}", "a"));
        for character in OTHERS {
            let code = place.replace("{c}", character);
            assert_eq!(parses(JavaScript, &code), twin, "{code:?}");
            assert!(refusal(JavaScript, &code).is_none(), "{code:?}");
        }
    }
    // Where the scanner asks of a letter or a digit it is not read.
    for code in [
        "a\n.\u{663}",
        "a?.\u{663}",
        "a\nin\u{e9}",
        "a\ninstanceof\u{e9}",
    ] {
        assert!(refusal(JavaScript, code).is_some(), "{code:?}");
    }
    // Anywhere else it is a name, read as its ASCII twin is.
    for code in [
        "this.\u{e9}tat = 1",
        "console.log(Math.\u{3c0})",
        "f([...\u{e9}l\u{e9}ments])",
        "x = in\u{e9}l\u{e9}gant",
    ] {
        assert!(refusal(JavaScript, code).is_none(), "{code:?}");
    }
}
