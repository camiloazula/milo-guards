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

/// Where a character stands in each Ruby code below, whether the code is read
/// when it is a space or a blank there, and whether it is read when it is
/// any other character past ASCII (a letter, a digit, an emoji).
const RUBY_PLACES: [(&str, bool, bool); 21] = [
    // Where the scanner asks of a space.
    ("x = %w[a{c}b]", false, true),
    ("x = %W[a{c}b #{1}]", false, true),
    ("x = %i[a{c}b]", false, true),
    ("x = %I[a{c}b]", false, true),
    ("f(*{c}a)", false, true),
    ("f(**{c}a)", false, true),
    ("f(&{c}a)", false, true),
    // Where it asks of a letter or a digit too.
    ("x = /a/{c}", false, false),
    ("x = %r{a}i{c}", false, false),
    ("puts \"#${c}\"", false, false),
    ("puts \"#$-{c}\"", false, false),
    ("puts \"#@{c}\"", false, false),
    ("puts \"#@@{c}\"", false, false),
    ("x = -{c}", false, false),
    ("h = {a{c}: 1}", false, false),
    ("a{c}!", false, false),
    // Where it is text, or a name.
    ("puts \"a{c}b\"", true, true),
    ("puts 'a{c}b' # {c}", true, true),
    ("x = /a{c}b/i", true, true),
    ("x = %q(a{c}) + %Q(b{c})", true, true),
    ("a{c} = 1; puts a{c}", true, true),
];

#[test]
fn ruby_is_read_the_same_whatever_a_library_may_class_past_ascii() {
    use milo_guards_code::{parses, refusal, Language::Ruby};
    for (place, blank_read, other_read) in RUBY_PLACES {
        // The code, with a letter in the place, parses: the cases are about
        // the character, and not about a syntax error.
        assert!(parses(Ruby, &place.replace("{c}", "a")), "{place}");
        for character in BLANKS {
            let code = place.replace("{c}", character);
            assert_eq!(refusal(Ruby, &code).is_none(), blank_read, "{code:?}");
            assert_eq!(parses(Ruby, &code), blank_read, "{code:?}");
        }
        for character in OTHERS {
            let code = place.replace("{c}", character);
            assert_eq!(refusal(Ruby, &code).is_none(), other_read, "{code:?}");
            assert_eq!(parses(Ruby, &code), other_read, "{code:?}");
        }
    }
}

#[test]
fn ruby_after_a_backslash_is_not_read_when_a_blank_stands_there() {
    use milo_guards_code::{refusal, Language::Ruby};
    // Ruby reads a backslash and a line end only, so this is no code that
    // parses, but the scanner asks whether the character is a space.
    for character in BLANKS {
        for code in [
            format!("x = 1 + \\{character}\n2"),
            format!("x = 1 + \\\r{character}2"),
        ] {
            assert!(refusal(Ruby, &code).is_some(), "{code:?}");
        }
    }
    for character in OTHERS {
        let code = format!("x = 1 + \\{character}\n2");
        assert!(refusal(Ruby, &code).is_none(), "{code:?}");
    }
}

#[test]
fn ruby_says_why_it_does_not_read_code() {
    use milo_guards_code::{parses, refusal, Language::Ruby};
    let host = "holds a character that some systems read as a space or a letter";
    assert_eq!(refusal(Ruby, "x = %w[a\u{3000}b]"), Some(host));
    assert_eq!(refusal(Ruby, "x = %w[a b]"), None);
    // More literals open at once than the grammar's scanner holds.
    let fields = |n: usize| format!("x = {}{}", "\"#{".repeat(n), "}\"".repeat(n));
    let holds = "has more than the grammar's scanner holds";
    assert_eq!(refusal(Ruby, &fields(64)), None);
    assert_eq!(refusal(Ruby, &fields(65)), Some(holds));
    // The reason of the scanner's limits comes first, with a character past
    // ASCII in the code too.
    assert_eq!(
        refusal(Ruby, &format!("{} + %w[a\u{3000}b]", fields(65))),
        Some(holds)
    );
    // Brackets in a string count on the bytes alone, past the depth the
    // reader parses.
    let brackets = |n: usize| format!("puts '{}'", "(".repeat(n));
    assert!(parses(Ruby, &brackets(400)));
    assert!(!parses(Ruby, &brackets(401)));
}
