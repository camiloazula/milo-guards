//! Tests of how a pattern part matches a name, and of its shape.

use super::*;
use crate::spelling::glob::tokens::{class, Brackets, Token};

#[test]
fn a_name_in_any_case_is_matched_with_case_for_each_of_its_cases() {
    for pattern in [
        "rules.md",
        "RULES.MD",
        "[!R]ules.md",
        "[^R]ules.md",
        "[!A-Z]ules.md",
        "rules.m[!D]",
        "[R]ULES.*",
        "*.MD",
    ] {
        assert!(
            matches_in_any_case(pattern, "rules.md", Flavour::Posix, DOTGLOB_ON),
            "{pattern}"
        );
    }
    for pattern in ["*.log", "rules", "[!Rr]ules.md", "[!a-zA-Z]ules.md", "x*"] {
        assert!(
            !matches_in_any_case(pattern, "rules.md", Flavour::Posix, DOTGLOB_ON),
            "{pattern}"
        );
    }
    assert!(!matches_ignoring_case(
        "[!R]ules.md",
        "rules.md",
        Flavour::Posix,
        DOTGLOB_ON
    ));
}

#[test]
fn a_name_is_matched_in_any_case_part_for_part() {
    let any = |pattern, name, hidden| matches_in_any_case(pattern, name, Flavour::Posix, hidden);
    // Each of the name's cases is tried: as written, its lower case, its
    // upper case.
    assert!(any("a", "A", DOTGLOB_OFF));
    assert!(any("A", "a", DOTGLOB_OFF));
    assert!(any("[!R]ules.md", "Rules.md", DOTGLOB_OFF));
    assert!(!any("x", "A", DOTGLOB_OFF));
    // A star takes as many characters as it needs, and the rest must follow.
    assert!(any("*ab", "aab", DOTGLOB_OFF));
    assert!(any("*ab", "AAB", DOTGLOB_OFF));
    assert!(!any("*ab", "aac", DOTGLOB_OFF));
    assert!(any("a*b*c", "axxbyyc", DOTGLOB_OFF));
    assert!(!any("a*b*c", "axxbyy", DOTGLOB_OFF));
    assert!(any("a*", "A", DOTGLOB_OFF));
    assert!(any("*a*", "xAx", DOTGLOB_OFF));
    assert!(any("?b", "Ab", DOTGLOB_OFF));
    assert!(!any("x*", "ab", DOTGLOB_OFF));
    assert!(any("**a", "ba", DOTGLOB_OFF));
    // A leading dot is matched only by a pattern that starts with one, or
    // with `hidden`.
    assert!(!any("*.md", ".md", DOTGLOB_OFF));
    assert!(any("*.md", ".md", DOTGLOB_ON));
    assert!(any(".*", ".x", DOTGLOB_OFF));
    assert!(!any("*", ".x", DOTGLOB_OFF));
}

#[test]
fn an_unclosed_class_swallows_the_rest_and_is_a_catch_all() {
    assert_eq!(shape("[*", Flavour::Posix), Shape::All);
}

#[test]
fn a_class_element_is_a_short_name_between_its_marks() {
    let posix = Flavour::Posix;
    // A name too long to be a class (`[:` and sixteen characters or more
    // before the `:]`) is no element: the bracket closes at the first `]`.
    assert!(!matches(
        "[[:aaaaaaaaaaaaaaaaaaaaaaaa:]]x",
        "bx",
        posix,
        DOTGLOB_OFF
    ));
    assert!(matches(
        "[[:aaaaaaaaaaaaaaaaaaaaaaaa:]]x",
        "a]x",
        posix,
        DOTGLOB_OFF
    ));
    // A short one is, and one that names no class matches anything.
    assert!(matches("[[:zzz:]]x", "bx", posix, DOTGLOB_OFF));
}

#[test]
fn the_shape_of_a_pattern_skips_the_parts_that_name_nothing() {
    let posix = Flavour::Posix;
    // `.` and empty parts name no entry: they are no hidden name and no
    // last part.
    assert_eq!(shape("*/./*.log", posix), Shape::Entries);
    assert_eq!(shape("*.log/", posix), Shape::Entries);
    assert_eq!(shape("*.log//", posix), Shape::Entries);
    assert_eq!(shape("./*", posix), Shape::All);
    assert_eq!(shape("*/.*", posix), Shape::Hidden);
    assert_eq!(shape("*/../*.log", posix), Shape::Entries);
}

/// Which marks the scan of each bracket starts with.
#[derive(Clone, Copy)]
enum Marks {
    /// The marks the scans before it left.
    Shared,
    /// None.
    Fresh,
}

fn brackets(
    pattern: &str,
    windows: bool,
    reading: Brackets,
    marks: Marks,
) -> Vec<Option<(Token, usize)>> {
    let chars: Vec<char> = pattern.chars().collect();
    let last_close = chars.iter().rposition(|c| *c == ']');
    let mut dead = vec![false; chars.len()];
    let (mut at, mut out) = (0, Vec::new());
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        match c {
            '`' if windows && at < chars.len() => at += 1,
            '[' if last_close.is_some_and(|close| at <= close) => {
                let mut clean = vec![false; chars.len()];
                let held = match marks {
                    Marks::Shared => &mut dead,
                    Marks::Fresh => &mut clean,
                };
                let read = class(&chars[at..], windows, reading, &mut held[at..]);
                if let Some((_, used)) = &read {
                    at += used;
                }
                out.push(read);
            }
            _ => {}
        }
    }
    out
}

#[test]
fn a_failed_scan_marks_only_what_fails_the_same_way_from_elsewhere() {
    // Every pattern of up to six of the characters that make or break a
    // bracket. Each `[` reads the same with the marks of the scans before it
    // as with none.
    let alphabet = ['[', ']', ':', '=', '.', 'a', '-', '!', '`'];
    let mut patterns = vec![String::new()];
    let mut from = 0;
    for _ in 0..6 {
        let to = patterns.len();
        for at in from..to {
            for c in alphabet {
                let mut longer = patterns[at].clone();
                longer.push(c);
                patterns.push(longer);
            }
        }
        from = to;
    }
    for pattern in &patterns {
        for (windows, reading) in [
            (false, Brackets::Bash),
            (false, Brackets::Zsh),
            (true, Brackets::Bash),
        ] {
            assert_eq!(
                brackets(pattern, windows, reading, Marks::Shared),
                brackets(pattern, windows, reading, Marks::Fresh),
                "{pattern:?} windows: {windows} reading: {reading:?}"
            );
        }
    }
}

#[test]
fn a_bracket_after_a_failed_scan_is_still_read() {
    let posix = Flavour::Posix;
    // The first `[` fails: its only `]` closes an element. It is a plain
    // `[`, and the `[` of the element opens a bracket of its own.
    assert!(matches("[[:a:]", "[a", posix, DOTGLOB_OFF));
    assert!(matches("[[:a:]", "[:", posix, DOTGLOB_OFF));
    assert!(!matches("[[:a:]", "[b", posix, DOTGLOB_OFF));
    assert!(matches("[a[:a:]", "[aa", posix, DOTGLOB_OFF));
    assert!(matches("[a[:a:]", "[a:", posix, DOTGLOB_OFF));
    assert!(!matches("[a[:a:]", "[ab", posix, DOTGLOB_OFF));
}

#[test]
fn stars_backtrack() {
    let posix = Flavour::Posix;
    assert!(matches("a*b*c", "aXbYbc", posix, DOTGLOB_OFF));
    assert!(matches("a**c", "ac", posix, DOTGLOB_OFF));
    assert!(matches("*b", "abb", posix, DOTGLOB_OFF));
    assert!(!matches("a*b", "abc", posix, DOTGLOB_OFF));
    assert!(!matches("a?", "a", posix, DOTGLOB_OFF));
    assert!(matches("*", "", posix, DOTGLOB_OFF));
    assert!(matches("", "", posix, DOTGLOB_OFF));
    assert!(!matches("", "a", posix, DOTGLOB_OFF));
}

#[test]
fn a_part_is_a_pattern_when_it_holds_a_wildcard() {
    assert!(has_wildcard("a[b"));
    assert!(!has_wildcard("a.b"));
}
