//! Counts the function summaries that open as a noun phrase, not with a verb.
//!
//! GUIDELINES puts a function's summary in the third person: it opens with a
//! verb such as "Returns", "Judges" or "Reads". A function that returns a
//! `bool` may open with "Whether". A summary that opens with any other word,
//! such as "The", "A" or "What", is a noun phrase. It names a thing where the
//! summary should say what the function does.
//!
//! A summary that opens with no word, such as a code span or a link, is left
//! to the count of summaries with no verb in [`super::summaries`].

use super::summaries::{doc_blocks, documents_a_function, summary};
use super::{count_of, packages, root, source_folder};

/// The most function doc comments each crate may hold whose summary is a noun phrase.
///
/// [`noun_phrase_summaries`] says which doc comments those are. Every
/// ceiling is 0 but the shell's, which only goes down.
const NOUN_PHRASE_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The words besides a third-person verb that may open a function's summary.
///
/// "Whether" opens the summary of a function that returns a `bool`.
const ALLOWED_OPENINGS: [&str; 1] = ["Whether"];

/// The capitalised words that end in "s" but are not third-person verbs.
///
/// Each is a plural noun or another word that opens a noun phrase.
/// [`opens_with_a_third_person_verb`] reads every other such word as a verb.
const NOT_THIRD_PERSON: [&str; 26] = [
    "Always",
    "Arguments",
    "Commands",
    "Its",
    "Keys",
    "Lines",
    "Machines",
    "Members",
    "Operands",
    "Parts",
    "Programs",
    "Rows",
    "Sandboxes",
    "Scripts",
    "Seeds",
    "Shapes",
    "Spans",
    "Statements",
    "Strings",
    "This",
    "Thus",
    "Tracers",
    "Unless",
    "Windows",
    "Words",
    "Workflows",
];

/// Counts the function doc comments of `source` whose summary is a noun phrase.
///
/// A summary counts when it opens with a letter and
/// [`opens_with_a_third_person_verb`] says it does not open with a verb.
pub(super) fn noun_phrase_summaries(source: &str) -> usize {
    doc_blocks(source)
        .iter()
        .filter(|block| documents_a_function(block.item))
        .filter_map(|block| summary(&block.lines))
        .filter(|sentence| sentence.starts_with(|c: char| c.is_ascii_alphabetic()))
        .filter(|sentence| !opens_with_a_third_person_verb(sentence))
        .count()
}

/// Whether `sentence` opens with a third-person verb or an allowed word.
///
/// The first word is the letters before the first other character. It is a
/// third-person verb when it is capitalised, ends in "s" but not "ss", and is
/// not in [`NOT_THIRD_PERSON`]. A space, a comma, a full stop or the end
/// must follow it, so the possessive "Python's" is no verb.
fn opens_with_a_third_person_verb(sentence: &str) -> bool {
    let end = sentence
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(sentence.len());
    let (word, rest) = sentence.split_at(end);
    let whole_word = rest.is_empty() || rest.starts_with([' ', ',', '.']);
    if !whole_word {
        return false;
    }
    if ALLOWED_OPENINGS.contains(&word) {
        return true;
    }
    let capitalised = word.starts_with(|c: char| c.is_ascii_uppercase())
        && word[1..].bytes().all(|b| b.is_ascii_lowercase());
    capitalised
        && word.ends_with('s')
        && !word.ends_with("ss")
        && !NOT_THIRD_PERSON.contains(&word)
}

#[test]
fn no_crate_holds_more_noun_phrase_summaries_than_its_ceiling() -> Result<(), String> {
    let root = root();
    let mut problems = Vec::new();
    for (name, ceiling) in NOUN_PHRASE_CEILINGS {
        let folder = source_folder(name);
        let found = count_of(&root, &folder, noun_phrase_summaries)?;
        if found > ceiling {
            problems.push(format!(
                "{folder} has {found} function doc comments whose summary is a noun phrase, \
                 above its ceiling of {ceiling}: open the new one with a verb, such as \
                 \"Returns …\", or with \"Whether\" for a `bool`"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn every_crate_has_a_noun_phrase_ceiling() -> Result<(), String> {
    let folders = packages(&root().join("crates"))?;
    let named: Vec<&str> = NOUN_PHRASE_CEILINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        folders, named,
        "NOUN_PHRASE_CEILINGS names each crate under `crates/`"
    );
    Ok(())
}

#[test]
fn a_function_summary_that_opens_with_no_verb_is_a_noun_phrase() {
    for summary in [
        "/// The word it reads.\nfn f() {}\n",
        "/// A list of the words.\nfn f() {}\n",
        "/// What the line writes.\nfn f() {}\n",
        "/// Python's `exec`.\nfn f() {}\n",
        "/// Words of the line.\nfn f() {}\n",
        "/// Read the word.\nfn f() {}\n",
        "/// zsh's `repeat`.\nfn f() {}\n",
        "/// Access to the file.\nfn f() {}\n",
    ] {
        assert_eq!(noun_phrase_summaries(summary), 1, "{summary}");
    }
    for summary in [
        "/// Returns the word.\nfn f() {}\n",
        "/// Reads it.\nfn f() {}\n",
        "/// Whether it reads.\nfn f() {}\n",
        "/// Is it read, as a `bool`.\nfn f() {}\n",
        "/// `text` quoted.\nfn f() {}\n",
        "/// [`read`] of the word.\nfn f() {}\n",
        "/// The word it reads.\nconst X: u8 = 0;\n",
        "/// The module.\n",
    ] {
        assert_eq!(noun_phrase_summaries(summary), 0, "{summary}");
    }
}
