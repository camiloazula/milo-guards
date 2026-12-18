//! No page holds more long sentences than its ceiling.
//!
//! A long sentence has more than 30 words, the guideline's limit. The pages
//! read are:
//! - every Markdown file under `docs/design/`;
//! - every Markdown file at the repository's root and directly in `docs/`,
//!   but those [`NOT_READ`] names.
//!
//! Every page's ceiling is 0, but those [`CEILINGS`] names. A count above its
//! ceiling fails. A pull request that shortens a page lowers its ceiling to
//! the new count, so the limit only goes down.
//!
//! Four more checks hold the pages to the guidelines:
//! - A design page over [`LONG_PAGE_LINES`] lines has a "Read this first"
//!   section, as CONTRIBUTING.md promises.
//! - No page names a review, which is history. Each use of the word that
//!   [`REVIEW_ALLOWED`] lists is a process or a GitHub object instead.
//! - No page holds more compressed sentences than its ceiling in
//!   [`COMPRESSED_CEILINGS`]. A compressed sentence is a link followed by at
//!   most five words, a sentence that holds "is that one", or one that opens
//!   with "That is" or "It is when".
//! - No table cell holds more than [`MOST_CELL_WORDS`] words. A longer cell
//!   is prose, and goes below its table.
//!
//! Sentences are cut as `comment_style/main.rs` cuts comment sentences:
//!
//! - A run of lines ends at a blank line.
//! - Each list item starts a run of its own, since it is a case, not part
//!   of a sentence.
//! - A heading is a run of its own.
//! - A fenced code block, a table row and an HTML line are not prose, so
//!   they are not read.
//! - A sentence ends at a full stop, question mark or exclamation mark
//!   followed by a space and a capital letter.
//! - A sentence's length is its words, split at white space.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::{Path, PathBuf};

/// The most words a sentence of a page has before it is too long.
const MOST_WORDS: usize = 30;

/// The pages that may hold long sentences, each with how many.
///
/// Each page is named by its path from the repository's root.
///
/// Every other page holds none. Lower a ceiling when a change brings its count
/// down.
///
/// `README.md` keeps the Apache-2.0 contribution notice word for word, as
/// the licence writes it: one sentence of 34 words.
const CEILINGS: [(&str, usize); 1] = [("README.md", 1)];

/// The Markdown files at the root and in `docs/` that are not read.
///
/// Each comes with why.
const NOT_READ: [(&str, &str); 3] = [
    (
        "CHANGELOG.md",
        "history: it keeps each release's lines as they were written",
    ),
    (
        "CLAUDE.md",
        "agent instructions: each point of the architecture is one numbered line",
    ),
    (
        "AGENTS.md",
        "agent instructions: each point of the architecture is one numbered line",
    ),
];

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns every `.md` file in `dir`, and below it when `deep` is set.
fn markdown_in(dir: &Path, deep: bool, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if kind.is_dir() {
            if deep {
                markdown_in(&path, deep, found)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(path);
        }
    }
    Ok(())
}

/// Returns the pages this test reads, sorted.
///
/// Each is named by its path from the root, with `/` for separators.
fn pages(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut files = Vec::new();
    markdown_in(root, false, &mut files)?;
    markdown_in(&root.join("docs"), false, &mut files)?;
    markdown_in(&root.join("docs").join("design"), true, &mut files)?;
    let mut named: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|file| {
            let relative = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            (relative, file)
        })
        .filter(|(name, _)| !NOT_READ.iter().any(|(skipped, _)| skipped == name))
        .collect();
    named.sort();
    Ok(named)
}

/// Whether a line is HTML, such as the README's centred logo: not prose.
fn is_html(body: &str) -> bool {
    body.starts_with('<')
}

/// Returns the text of each run of prose lines in `page`.
///
/// A blank line ends a run. A list item starts one, and a heading is one. Table
/// rows, HTML lines and the lines of a fenced block are left out.
fn prose_runs(page: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut fenced = false;
    for line in page.lines() {
        let body = line.trim();
        if body.starts_with("```") || body.starts_with("~~~") {
            runs.push(current.join(" "));
            current.clear();
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if body.is_empty() || body.starts_with('|') || is_html(body) {
            runs.push(current.join(" "));
            current.clear();
            continue;
        }
        if body.starts_with('#') {
            runs.push(current.join(" "));
            runs.push(body.to_string());
            current.clear();
            continue;
        }
        if starts_a_case(body) {
            runs.push(current.join(" "));
            current.clear();
        }
        current.push(body);
    }
    runs.push(current.join(" "));
    runs.retain(|run| !run.is_empty());
    runs
}

/// Whether a line starts a list item (`- `, `* `, `+ `, `1. `).
fn starts_a_case(body: &str) -> bool {
    let numbered = body.split_once(". ").is_some_and(|(number, _)| {
        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
    });
    numbered || ["- ", "* ", "+ "].iter().any(|mark| body.starts_with(mark))
}

/// Returns the sentences of `text`.
///
/// A sentence ends at `.`, `?` or `!` when a space and a capital letter follow.
fn sentences(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    for at in 0..bytes.len() {
        let ends = matches!(bytes[at], b'.' | b'?' | b'!');
        let next = text.get(at + 1..).and_then(|rest| rest.strip_prefix(' '));
        if ends && next.is_some_and(|rest| rest.starts_with(|c: char| c.is_uppercase())) {
            found.push(&text[start..=at]);
            start = at + 2;
        }
    }
    found.push(&text[start..]);
    found
}

/// Returns how many sentences of `page`'s prose are over [`MOST_WORDS`] words.
fn long_sentences(page: &str) -> usize {
    prose_runs(page)
        .iter()
        .flat_map(|run| {
            sentences(run)
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|sentence| sentence.split_whitespace().count() > MOST_WORDS)
        .count()
}

#[test]
fn no_page_holds_more_long_sentences_than_its_ceiling() -> Result<(), String> {
    let mut problems = Vec::new();
    for (name, file) in pages(&root())? {
        let page = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let count = long_sentences(&page);
        let ceiling = CEILINGS
            .iter()
            .find(|(page, _)| *page == name)
            .map_or(0, |(_, ceiling)| *ceiling);
        if count > ceiling {
            problems.push(format!(
                "{name} has {count} sentences over {MOST_WORDS} words, \
                 above its ceiling of {ceiling}: split the new one"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn every_ceiling_and_every_page_left_out_names_a_page() -> Result<(), String> {
    let root = root();
    let read: Vec<String> = pages(&root)?.into_iter().map(|(name, _)| name).collect();
    for (name, _) in CEILINGS {
        assert!(
            read.iter().any(|page| page == name),
            "CEILINGS names `{name}`, which is not a page this test reads"
        );
    }
    for (name, _) in NOT_READ {
        assert!(
            root.join(name).is_file(),
            "NOT_READ names `{name}`, which does not exist"
        );
    }
    Ok(())
}

#[test]
fn the_pages_read_include_the_top_level_ones() -> Result<(), String> {
    let read: Vec<String> = pages(&root())?.into_iter().map(|(name, _)| name).collect();
    for page in [
        "README.md",
        "CONTRIBUTING.md",
        "GUIDELINES.md",
        "SECURITY.md",
        "docs/maintainers.md",
        "docs/design/architecture.md",
        "docs/design/shell/code-map.md",
    ] {
        assert!(read.iter().any(|name| name == page), "`{page}` is not read");
    }
    assert!(!read.iter().any(|name| name.starts_with("docs/releases/")));
    Ok(())
}

#[test]
fn a_sentence_is_long_only_past_thirty_words() {
    let thirty = "word ".repeat(30);
    let page = format!("{}.\nShort one.\n", thirty.trim_end());
    assert_eq!(long_sentences(&page), 0);
    let page = format!("{thirty}more.\n");
    assert_eq!(long_sentences(&page), 1);
}

#[test]
fn pages_are_read_by_run_and_code_and_tables_are_left_out() {
    let long = "word ".repeat(20);
    // A run is cut at a blank line: 20 + 20 words stay two sentences.
    let page = format!("{long}\n\n{long}\n");
    assert_eq!(long_sentences(&page), 0);
    // Without the blank line they join into one.
    let page = format!("{long}\n{long}\n");
    assert_eq!(long_sentences(&page), 1);
    // A fenced block is not prose.
    let page = format!("```\n{long} {long}\n```\n");
    assert_eq!(long_sentences(&page), 0);
    // A table row is not prose.
    let page = format!("| {long} {long} |\n");
    assert_eq!(long_sentences(&page), 0);
    // An HTML line is not prose.
    let page = format!("<p align=\"center\">\n<img alt=\"{long} {long}\">\n</p>\n");
    assert_eq!(long_sentences(&page), 0);
    // Each list item and each heading is read apart from the lines around it.
    let page = format!("{long}\n- {long}\n* {long}\n1. {long}\n# {long}\n{long}\n");
    assert_eq!(long_sentences(&page), 0);
    // A list item's wrapped lines are part of it.
    let page = format!("- {long}\n  {long}\n");
    assert_eq!(long_sentences(&page), 1);
}

/// The most lines a design page has before it needs a "Read this first"
/// section.
const LONG_PAGE_LINES: usize = 800;

/// The heading of the section that tells a newcomer what to read first.
const READ_THIS_FIRST: &str = "## Read this first";

/// The words of a review, which a page never names.
///
/// A page says what a thing is, not which review found it.
const REVIEW_WORDS: [&str; 5] = ["review", "reviews", "reviewed", "reviewer", "reviewers"];

/// The uses of a review word a page may hold.
///
/// Each is a phrase of one page, with why it is not history.
///
/// A use is allowed when its sentence holds the phrase, white space and line
/// breaks as one space.
const REVIEW_ALLOWED: [(&str, &str, &str); 8] = [
    (
        "CONTRIBUTING.md",
        "A reviewer reads the diff",
        "the review of a pull request, a step of submitting a change",
    ),
    (
        "CONTRIBUTING.md",
        "a ticket or a review",
        "the rule that a test file is never named after a review",
    ),
    (
        "GUIDELINES.md",
        "an issue or a review",
        "the rule that a test file is never named after a review",
    ),
    (
        "GUIDELINES.md",
        "no ticket, no review",
        "the rule that a comment names no review",
    ),
    (
        "GUIDELINES.md",
        "refuses the word review",
        "the rule of this check",
    ),
    (
        "GUIDELINES.md",
        "not a past review",
        "the rule of this check",
    ),
    (
        "docs/design/architecture.md",
        "the issue or the review",
        "the rule that a test file is never named after a review",
    ),
    (
        "docs/design/shell/secrets.md",
        "a comment or a review",
        "a pull request review, which `gh` can post from a file",
    ),
];

/// The pages that may hold compressed sentences, each with how many.
///
/// Every other page holds none. Lower a ceiling when a change brings its count
/// down.
const COMPRESSED_CEILINGS: [(&str, usize); 0] = [];

/// The most words of a sentence that starts with a link and is still
/// compressed.
const MOST_LINK_WORDS: usize = 6;

/// Whether `page` is long enough to need a "Read this first" section.
///
/// The page is a design page, by its path from the root.
fn needs_read_this_first(name: &str, page: &str) -> bool {
    name.starts_with("docs/design/") && page.lines().count() > LONG_PAGE_LINES
}

/// Returns the review words in `page`'s prose that no phrase of `allowed`
/// covers.
fn review_words(page: &str, allowed: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for run in prose_runs(page) {
        for sentence in sentences(&run) {
            if allowed.iter().any(|phrase| sentence.contains(phrase)) {
                continue;
            }
            found.extend(
                sentence
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|word| REVIEW_WORDS.contains(&word.to_lowercase().as_str()))
                    .map(|_| sentence.to_string()),
            );
        }
    }
    found
}

/// Whether a sentence of a page is compressed.
///
/// A page's sentence is compressed in two cases:
/// - It starts with a link to code, such as ``[`judge`](…)``, and has at
///   most [`MOST_LINK_WORDS`] words. A link with words, such as a pointer
///   to the page that explains a rule, is navigation, not a sentence.
/// - It holds "is that one", but not between quotes, as a page that names
///   the check quotes it.
/// - It opens with "That is" or "It is when", which name no subject. A list
///   item's mark is read past.
///
/// A link reference definition, `[name]: target`, is not a sentence.
fn is_compressed(sentence: &str) -> bool {
    let is_definition = sentence
        .split_once(']')
        .is_some_and(|(_, rest)| rest.starts_with(':'));
    let short_link = sentence.starts_with("[`")
        && !is_definition
        && sentence.split_whitespace().count() <= MOST_LINK_WORDS;
    let lower = sentence.to_lowercase();
    let points_back = lower.contains("is that one") && !lower.contains("\"is that one\"");
    let text = sentence.trim_start();
    let text = ["- ", "* ", "+ "]
        .iter()
        .find_map(|mark| text.strip_prefix(mark))
        .unwrap_or(text);
    let no_subject = ["That is ", "That is,", "It is when "]
        .iter()
        .any(|opener| text.starts_with(opener));
    short_link || points_back || no_subject
}

/// Returns how many sentences of `page`'s prose are compressed.
fn compressed_sentences(page: &str) -> usize {
    prose_runs(page)
        .iter()
        .flat_map(|run| {
            sentences(run)
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|sentence| is_compressed(sentence))
        .count()
}

#[test]
fn every_long_design_page_says_what_to_read_first() -> Result<(), String> {
    let mut missing = Vec::new();
    for (name, file) in pages(&root())? {
        let page = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        if needs_read_this_first(&name, &page)
            && !page.lines().any(|line| line.trim_end() == READ_THIS_FIRST)
        {
            missing.push(name);
        }
    }
    assert!(
        missing.is_empty(),
        "these design pages are over {LONG_PAGE_LINES} lines and have no \
         `{READ_THIS_FIRST}` section, a table of which sections to read first: {}",
        missing.join(", ")
    );
    Ok(())
}

#[test]
fn no_page_names_a_review() -> Result<(), String> {
    let mut problems = Vec::new();
    for (name, file) in pages(&root())? {
        let page = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let allowed: Vec<&str> = REVIEW_ALLOWED
            .iter()
            .filter(|(allowed_page, _, _)| *allowed_page == name)
            .map(|(_, phrase, _)| *phrase)
            .collect();
        for sentence in review_words(&page, &allowed) {
            problems.push(format!("{name}: {sentence}"));
        }
    }
    assert!(
        problems.is_empty(),
        "say what a thing is, not which review found it:\n{}",
        problems.join("\n")
    );
    Ok(())
}

#[test]
fn every_allowed_review_phrase_is_on_its_page() -> Result<(), String> {
    let root = root();
    for (name, phrase, _) in REVIEW_ALLOWED {
        let page =
            fs::read_to_string(root.join(name)).map_err(|e| format!("cannot read {name}: {e}"))?;
        let found = prose_runs(&page).iter().any(|run| run.contains(phrase));
        assert!(
            found,
            "REVIEW_ALLOWED names `{phrase}`, which `{name}` no longer holds"
        );
    }
    Ok(())
}

#[test]
fn no_page_holds_more_compressed_sentences_than_its_ceiling() -> Result<(), String> {
    let mut problems = Vec::new();
    for (name, file) in pages(&root())? {
        let page = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let count = compressed_sentences(&page);
        let ceiling = COMPRESSED_CEILINGS
            .iter()
            .find(|(page, _)| *page == name)
            .map_or(0, |(_, ceiling)| *ceiling);
        if count > ceiling {
            problems.push(format!(
                "{name} has {count} compressed sentences, above its ceiling of \
                 {ceiling}: give the new one a subject, a verb and an object"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn a_page_needs_a_read_this_first_only_past_its_lines_in_the_design_folder() {
    let short = "line\n".repeat(LONG_PAGE_LINES);
    let long = "line\n".repeat(LONG_PAGE_LINES + 1);
    assert!(!needs_read_this_first("docs/design/x.md", &short));
    assert!(needs_read_this_first("docs/design/shell/x.md", &long));
    assert!(!needs_read_this_first("CONTRIBUTING.md", &long));
}

#[test]
fn a_review_word_is_found_but_an_allowed_phrase_is_not() {
    let page = "Each round of review found one.\n\nThe reviewer tried it.\n";
    assert_eq!(review_words(page, &[]).len(), 2);
    let page = "Never named after a ticket or a\nreview.\n\nReviewing code.\n";
    assert!(review_words(page, &["a ticket or a review"]).is_empty());
    assert!(review_words("A preview of it.\n", &[]).is_empty());
}

#[test]
fn a_short_sentence_that_opens_with_a_link_or_points_back_is_compressed() {
    assert!(is_compressed("[`split_on`] a host with no drives."));
    assert!(is_compressed("Then the same finding is that one."));
    assert!(!is_compressed(
        "[`split_on`] splits a line for a host with no drives."
    ));
    assert!(!is_compressed("[Fuzzing]: docs/maintainers.md"));
    assert!(!is_compressed(
        "[Architecture](docs/design/architecture.md)"
    ));
    assert!(!is_compressed(
        "A sentence that points back with \"is that one\"."
    ));
    assert!(is_compressed("That is the folder it starts in."));
    assert!(is_compressed("- It is when the path goes up."));
    assert!(!is_compressed("That one is the folder it starts in."));
}

/// The most words a table cell holds before it is prose.
const MOST_CELL_WORDS: usize = 60;

/// Returns the line and words of each table cell of `page` that is too long.
///
/// A cell is too long past [`MOST_CELL_WORDS`] words.
///
/// A cell is the text between two `|` of a row. An escaped `\|` does not
/// end one.
fn long_cells(page: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (index, line) in page.lines().enumerate() {
        let row = line.trim();
        if !row.starts_with('|') {
            continue;
        }
        let mut previous = ' ';
        let mut cell = String::new();
        for c in row.chars().skip(1) {
            if c == '|' && previous != '\\' {
                let words = cell.split_whitespace().count();
                if words > MOST_CELL_WORDS {
                    found.push((index + 1, words));
                }
                cell.clear();
            } else {
                cell.push(c);
            }
            previous = c;
        }
    }
    found
}

#[test]
fn no_table_cell_holds_more_words_than_its_limit() -> Result<(), String> {
    let mut problems = Vec::new();
    for (name, file) in pages(&root())? {
        let page = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        for (line, words) in long_cells(&page) {
            problems.push(format!(
                "{name}:{line} has a table cell of {words} words, over \
                 {MOST_CELL_WORDS}: move the detail into prose below the table"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn a_cell_over_the_limit_is_found_and_an_escaped_bar_does_not_end_one() {
    let long = "word ".repeat(MOST_CELL_WORDS + 1);
    let page = format!("| a | b |\n| --- | --- |\n| x | {long}|\n");
    assert_eq!(long_cells(&page), vec![(3, MOST_CELL_WORDS + 1)]);
    let half = "word ".repeat(MOST_CELL_WORDS / 2 + 1);
    let escaped = format!("| {half}\\| {half}|\n");
    assert_eq!(long_cells(&escaped).len(), 1);
    let split = format!("| {half}| {half}|\n");
    assert!(long_cells(&split).is_empty());
    assert!(long_cells(&format!("{long}\n")).is_empty());
}
