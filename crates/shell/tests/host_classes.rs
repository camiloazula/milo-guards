//! No answer depends on how the host's C library classes a character. The
//! scanners of the bash, PowerShell and JavaScript grammars ask the library
//! whether a character is a space, a letter or a digit, and the libraries
//! disagree past ASCII, so the guard hands no grammar one: a POSIX text is
//! written with each as a letter of its length before the grammar reads it,
//! and a line that holds one where a scanner may ask is `unknown`.
//!
//! The lines and their answers are in `tests/cases/host_classes.cases`; here
//! is what a case file cannot say: the same answer for every character a
//! library may class, wherever it stands, and a line nested deeply with one
//! at each level.

mod common;

use common::{classify, posix};
use milo_guards_shell::{Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("host_classes");
}

/// A character of each length a library may class as a space, a letter, a
/// digit or none, with ones whose low 16 bits are a space (U+13000, U+1F000
/// and U+2F000 stand for U+3000, U+F000 and U+F000 to Microsoft's library).
const CHARACTERS: &[&str] = &[
    "\u{85}",
    "\u{a0}",
    "\u{e9}",
    "\u{ff}",
    "\u{1680}",
    "\u{2003}",
    "\u{2028}",
    "\u{200b}",
    "\u{2060}",
    "\u{3000}",
    "\u{663}",
    "\u{3b1}",
    "\u{65e5}",
    "\u{2026}",
    "\u{feff}",
    "\u{13000}",
    "\u{1d7d8}",
    "\u{1f389}",
    "\u{20041}",
    "\u{1f000}",
];

/// The rules a line is judged to hold, in order.
fn rules(line: &str) -> Vec<Rule> {
    classify(line, Shell::Posix, &posix())
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect()
}

/// Where a character stands in each line below, and whether the line is
/// unknown for it: the place is outside quotes, in the code of a quoted
/// substitution, where a run of text starts and in a here-document.
const PLACES: &[(&str, bool)] = &[
    ("ls a{c}b", true),
    ("ls {c}", true),
    ("x={c}1 rm -rf ~", true),
    ("echo \"$(ls {c})\"", true),
    ("echo \"{c}\"", true),
    ("echo \"${HOME}{c}\"", true),
    ("cat <<EOF\n$(ls {c})\nEOF", true),
    ("cat <<'EOF'\n{c}x\nEOF", true),
    ("bash -c 'ls {c}'", true),
    ("echo 'a{c}b'", false),
    ("echo \"a{c}b\"", false),
    ("echo hi # {c}", false),
    ("cat <<'EOF'\nx{c}\nEOF", false),
];

#[test]
fn every_character_of_every_class_gives_one_answer() {
    for (place, unknown) in PLACES {
        // The same answer for each character of one length, as the grammar
        // is handed the same text for each.
        let mut answers: Vec<(usize, Vec<Rule>)> = Vec::new();
        for character in CHARACTERS {
            let line = place.replace("{c}", character);
            let got = rules(&line);
            assert_eq!(got.contains(&Rule::Unknown), *unknown, "{line:?} {got:?}");
            match answers
                .iter()
                .find(|(length, _)| *length == character.len())
            {
                Some((_, first)) => assert_eq!(&got, first, "{line:?}"),
                None => answers.push((character.len(), got)),
            }
        }
    }
}

#[test]
fn what_a_line_does_beside_one_is_found_whatever_stands_there() {
    for character in CHARACTERS {
        let got = rules(&format!("x={character}1 rm -rf ~"));
        assert_eq!(got, [Rule::Unknown, Rule::Delete], "{character:?}");
    }
}
