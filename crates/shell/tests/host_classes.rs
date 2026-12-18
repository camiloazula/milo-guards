//! No answer depends on how the host's C library classes a character.
//!
//! The scanners of the bash, PowerShell and JavaScript grammars ask the library
//! whether a character is a space, a letter or a digit. The libraries disagree
//! past ASCII, so the guard hands no grammar such a character. A POSIX text is
//! written with each one as a letter of its length before the grammar reads it.
//! A line that holds one where a scanner may ask is `unknown`.
//!
//! The lines and their answers are in `tests/cases/host_classes.cases`. Here is
//! what a case file cannot say. Every character a library may class gets the
//! same answer, wherever it stands. A line nested deeply with one at each level
//! does too.

use crate::common;

use common::{judge_agreeing, posix};
use milo_guards_shell::{Rule, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("host_classes");
}

/// Characters past ASCII that some C library may read as a space or a blank.
///
/// There is one of each length.
///
/// It comes with ones whose low 16 bits are such a character to Microsoft's
/// library, such as U+13000 for U+3000.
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

/// Letters, digits, marks, symbols and emoji of each length.
///
/// No library is asked to read these as a space.
const OTHERS: &[&str] = &[
    "\u{e9}",
    "\u{ff}",
    "\u{663}",
    "\u{3b1}",
    "\u{65e5}",
    "\u{2026}",
    "\u{301}",
    "\u{1d7d8}",
    "\u{1f389}",
    "\u{20041}",
    "\u{1f000}",
];

/// Returns the rules a line is judged to hold, in order.
fn rules(line: &str) -> Vec<Rule> {
    judge_agreeing(line, Shell::Posix, &posix())
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect()
}

/// Where a character stands in each line below.
///
/// Each comes with whether the line is unknown for a blank there.
///
/// It is unknown outside quotes, in the code of a quoted substitution, after a
/// bare `$`, and in a here-document. It is not unknown where a run of text
/// starts, or where it follows an expansion.
const PLACES: &[(&str, bool)] = &[
    ("ls a{c}b", true),
    ("ls {c}", true),
    ("x={c}1 rm -rf ~", true),
    ("echo \"$(ls {c})\"", true),
    ("echo \"{c}\"", false),
    ("echo \"$(ls){c}\"", false),
    ("echo \"${HOME}{c}\"", false),
    ("echo \"$USER{c}!\"", false),
    ("echo \"${c}x\"", true),
    ("cat <<EOF\n$(ls {c})\nEOF", true),
    ("cat <<'EOF'\n{c}x\nEOF", true),
    ("bash -c 'ls {c}'", true),
    ("echo 'a{c}b'", false),
    ("echo \"a{c}b\"", false),
    ("echo hi # {c}", false),
    ("cat <<'EOF'\nx{c}\nEOF", false),
];

#[test]
fn every_blank_gives_one_answer() {
    for (place, unknown) in PLACES {
        // The same answer for each character of one length, as the grammar
        // is handed the same text for each.
        let mut answers: Vec<(usize, Vec<Rule>)> = Vec::new();
        for character in BLANKS {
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
fn any_other_character_gives_the_answer_of_its_ascii_twin() {
    for (place, _) in PLACES {
        let twin = rules(&place.replace("{c}", "a"));
        for character in OTHERS {
            let line = place.replace("{c}", character);
            assert_eq!(rules(&line), twin, "{line:?}");
        }
    }
}

#[test]
fn a_name_before_an_equals_sign_with_one_is_unknown_and_the_line_is_still_read() {
    for character in BLANKS.iter().chain(OTHERS) {
        for line in [
            format!("{character}=1 rm -rf ~"),
            format!("ca{character}=1 rm -rf ~"),
            format!("x=1 {character}=2 rm -rf ~"),
        ] {
            assert_eq!(rules(&line), [Rule::Unknown, Rule::Delete], "{line:?}");
        }
        // Where no name is, it is a word.
        let line = format!("echo {character}=1");
        assert_eq!(
            rules(&line).contains(&Rule::Unknown),
            BLANKS.contains(character)
        );
    }
}

/// Returns what a finding of `line` says it is about, as written in the line.
fn targets(line: &str) -> Vec<String> {
    judge_agreeing(line, Shell::Posix, &posix())
        .findings()
        .iter()
        .filter_map(|finding| finding.target.clone())
        .collect()
}

#[test]
fn a_target_shows_the_text_as_written_never_what_the_grammar_was_handed() {
    for character in OTHERS.iter().chain(BLANKS) {
        for line in [
            format!("rm -rf \"$HOME{character}\""),
            format!("rm -rf $HOME{character}/x"),
            format!("rm -rf /tmp/x${character}"),
            format!("rm -rf /tmp/{character}/x$1{character}"),
            format!("rm -rf ${{HOME}}{character}"),
        ] {
            for target in targets(&line) {
                assert!(
                    !target.contains(['\u{a1}', '\u{2020}', '\u{1f600}', '_']),
                    "{line:?} {target:?}"
                );
                assert!(
                    target.contains(character) || target == "~",
                    "{line:?} {target:?}"
                );
            }
        }
    }
}
