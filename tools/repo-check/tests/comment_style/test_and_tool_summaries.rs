//! Holds test and tool code to the summary rules that `src` keeps.
//!
//! Five counts of doc comments are kept per test or tool folder, the same
//! counts [`super::summaries`] and [`super::noun_phrases`] keep per crate:
//! - summaries that are missing or over 15 words;
//! - summaries that run into a second sentence;
//! - summaries with no verb;
//! - function summaries that are imperatives;
//! - function summaries that are noun phrases.
//!
//! A folder is a crate's `tests` or `examples`, or a package under `tools/`.

use super::noun_phrases::noun_phrase_summaries;
use super::summaries::{
    imperative_summaries, long_summaries, run_on_summaries, verbless_summaries,
};
use super::{count_of, root, test_and_tool_folders};

/// The most doc comments of each kind that one test or tool folder may hold.
struct Ceilings {
    /// Summaries that are missing or over 15 words.
    long: usize,
    /// Summaries that run into a second sentence.
    run_on: usize,
    /// Summaries with no verb.
    verbless: usize,
    /// Function summaries that are imperatives.
    imperative: usize,
    /// Function summaries that are noun phrases.
    noun_phrase: usize,
}

/// A folder whose every ceiling is 0.
const NONE: Ceilings = Ceilings {
    long: 0,
    run_on: 0,
    verbless: 0,
    imperative: 0,
    noun_phrase: 0,
};

/// The ceilings of each test or tool folder.
///
/// Every ceiling is 0 but the shell's, which only go down.
const CEILINGS: [(&str, Ceilings); 13] = [
    ("crates/code/tests", NONE),
    ("crates/core/tests", NONE),
    ("crates/file/tests", NONE),
    ("crates/guards/tests", NONE),
    ("crates/script/tests", NONE),
    ("crates/secrets/tests", NONE),
    ("crates/shell/examples", Ceilings { long: 1, ..NONE }),
    (
        "crates/shell/tests",
        Ceilings {
            long: 198,
            run_on: 12,
            verbless: 44,
            imperative: 10,
            noun_phrase: 180,
        },
    ),
    ("crates/url/tests", NONE),
    ("tools/fuzz", NONE),
    ("tools/grammar-check", NONE),
    ("tools/repo-check", NONE),
    ("tools/testkit", NONE),
];

/// Returns a line for each folder whose count is above its ceiling.
///
/// The function `count` counts, and `ceiling` picks the ceiling.
fn over_ceilings(
    count: fn(&str) -> usize,
    ceiling: fn(&Ceilings) -> usize,
    what: &str,
) -> Result<Vec<String>, String> {
    let root = root();
    let mut problems = Vec::new();
    for (folder, ceilings) in &CEILINGS {
        let found = count_of(&root, folder, count)?;
        let most = ceiling(ceilings);
        if found > most {
            problems.push(format!(
                "{folder} has {found} {what}, above its ceiling of {most}"
            ));
        }
    }
    Ok(problems)
}

/// Checks one count over every folder, and fails with each folder above its ceiling.
fn check(
    count: fn(&str) -> usize,
    ceiling: fn(&Ceilings) -> usize,
    what: &str,
) -> Result<(), String> {
    let problems = over_ceilings(count, ceiling, what)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_test_or_tool_folder_holds_more_doc_comments_without_a_short_summary_than_its_ceiling(
) -> Result<(), String> {
    check(
        long_summaries,
        |ceilings| ceilings.long,
        "doc comments whose summary is missing or over 15 words: \
         open the new one with a short sentence of what the item is or does",
    )
}

#[test]
fn no_test_or_tool_folder_holds_more_doc_comments_whose_summary_runs_on_than_its_ceiling(
) -> Result<(), String> {
    check(
        run_on_summaries,
        |ceilings| ceilings.run_on,
        "doc comments with more than one sentence before the first blank line: \
         put a blank `///` or `//!` line after the new one's summary",
    )
}

#[test]
fn no_test_or_tool_folder_holds_more_doc_comments_whose_summary_has_no_verb_than_its_ceiling(
) -> Result<(), String> {
    check(
        verbless_summaries,
        |ceilings| ceilings.verbless,
        "doc comments whose summary is not a sentence with a verb: \
         say what the new one is, does or returns",
    )
}

#[test]
fn no_test_or_tool_folder_holds_more_imperative_summaries_than_its_ceiling() -> Result<(), String> {
    check(
        imperative_summaries,
        |ceilings| ceilings.imperative,
        "function doc comments whose summary opens with a bare verb: \
         put the new one in the third person, such as \"Reads …\"",
    )
}

#[test]
fn no_test_or_tool_folder_holds_more_noun_phrase_summaries_than_its_ceiling() -> Result<(), String>
{
    check(
        noun_phrase_summaries,
        |ceilings| ceilings.noun_phrase,
        "function doc comments whose summary is a noun phrase: \
         open the new one with a verb, such as \"Checks …\", or with \"Whether\" for a `bool`",
    )
}

#[test]
fn every_test_and_tool_folder_has_summary_ceilings() -> Result<(), String> {
    let named: Vec<&str> = CEILINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        test_and_tool_folders()?,
        named,
        "test_and_tool_summaries::CEILINGS names each crate's `tests` and `examples`, and each tool"
    );
    Ok(())
}
