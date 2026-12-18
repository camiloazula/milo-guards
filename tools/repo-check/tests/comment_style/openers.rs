//! Counts the comment sentences that open with "That is" or "It is when".
//!
//! Both openings point back at the sentence before, so the reader reads that
//! one twice to learn what "that" or "it" is. A plain sentence names its
//! subject instead: "That is the folder it starts in" becomes "The cwd is
//! the folder it starts in".
//!
//! The count is kept per crate, over `crates/<name>/src`, and per test or
//! tool folder, as [`TEST_AND_TOOL_OPENER_CEILINGS`] lists them.

use super::{comment_runs, count_of, root, sentences, source_folder};

/// The sentence openings this count looks for.
const OPENINGS: [&str; 2] = ["That is", "It is when"];

/// The most sentences opening with "That is" or "It is when" each crate may hold.
///
/// Every ceiling is 0 but the shell's, which only goes down.
const OPENER_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 307),
    ("url", 0),
];

/// The most such sentences each test or tool folder may hold.
///
/// Every ceiling is 0 but the shell's, which only goes down.
const TEST_AND_TOOL_OPENER_CEILINGS: [(&str, usize); 13] = [
    ("crates/code/tests", 0),
    ("crates/core/tests", 0),
    ("crates/file/tests", 0),
    ("crates/guards/tests", 0),
    ("crates/script/tests", 0),
    ("crates/secrets/tests", 0),
    ("crates/shell/examples", 0),
    ("crates/shell/tests", 24),
    ("crates/url/tests", 0),
    ("tools/fuzz", 0),
    ("tools/grammar-check", 0),
    ("tools/repo-check", 0),
    ("tools/testkit", 0),
];

/// Counts the comment sentences of `source` that open with one of [`OPENINGS`].
pub(super) fn pointing_back_sentences(source: &str) -> usize {
    comment_runs(source)
        .iter()
        .flat_map(|run| {
            sentences(run)
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|sentence| OPENINGS.iter().any(|opening| opens_with(sentence, opening)))
        .count()
}

/// Whether `sentence` opens with `opening` as whole words.
fn opens_with(sentence: &str, opening: &str) -> bool {
    sentence
        .strip_prefix(opening)
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
}

/// Returns a line for each entry of `ceilings` whose count is above its ceiling.
///
/// The function `folder` gives the folder an entry's name counts.
fn over_ceilings(
    ceilings: &[(&str, usize)],
    folder: fn(&str) -> String,
) -> Result<Vec<String>, String> {
    let root = root();
    let mut problems = Vec::new();
    for &(name, ceiling) in ceilings {
        let folder = folder(name);
        let found = count_of(&root, &folder, pointing_back_sentences)?;
        if found > ceiling {
            problems.push(format!(
                "{folder} has {found} comment sentences that open with \"That is\" or \
                 \"It is when\", above its ceiling of {ceiling}: name the new one's subject"
            ));
        }
    }
    Ok(problems)
}

#[test]
fn no_crate_holds_more_sentences_that_point_back_than_its_ceiling() -> Result<(), String> {
    let problems = over_ceilings(&OPENER_CEILINGS, source_folder)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_test_or_tool_folder_holds_more_sentences_that_point_back_than_its_ceiling(
) -> Result<(), String> {
    let problems = over_ceilings(&TEST_AND_TOOL_OPENER_CEILINGS, str::to_string)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn every_folder_has_a_ceiling_for_sentences_that_point_back() -> Result<(), String> {
    let named: Vec<&str> = OPENER_CEILINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        super::packages(&root().join("crates"))?,
        named,
        "OPENER_CEILINGS names each crate under `crates/`"
    );
    let named: Vec<&str> = TEST_AND_TOOL_OPENER_CEILINGS
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(
        super::test_and_tool_folders()?,
        named,
        "TEST_AND_TOOL_OPENER_CEILINGS names each crate's `tests` and `examples`, and each tool"
    );
    Ok(())
}

#[test]
fn a_sentence_that_opens_with_that_is_or_it_is_when_points_back() {
    assert_eq!(
        pointing_back_sentences("// It reads. That is the folder.\n"),
        1
    );
    assert_eq!(pointing_back_sentences("/// That is, the folder.\n"), 1);
    assert_eq!(
        pointing_back_sentences("//! It is when the line ends.\n"),
        1
    );
    assert_eq!(pointing_back_sentences("// That isolates it.\n"), 0);
    assert_eq!(
        pointing_back_sentences("// It reads; that is the folder.\n"),
        0
    );
    assert_eq!(
        pointing_back_sentences("// It is what the line ends with.\n"),
        0
    );
    assert_eq!(pointing_back_sentences("let x = 1; // That is it.\n"), 0);
}
