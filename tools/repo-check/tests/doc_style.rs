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
//! Sentences are cut as `comment_style.rs` cuts comment sentences:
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

/// The pages that may hold long sentences, each with how many, by its path
/// from the repository's root. Every other page holds none. Lower a ceiling
/// when a change brings its count down.
///
/// `README.md` keeps the Apache-2.0 contribution notice word for word, as
/// the licence writes it: one sentence of 34 words.
const CEILINGS: [(&str, usize); 1] = [("README.md", 1)];

/// The Markdown files at the root and in `docs/` that are not read, each
/// with why.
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

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Every `.md` file in `dir`, and below it when `deep` is set.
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

/// The pages this test reads, each by its path from the root with `/` for
/// separators, sorted.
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

/// The text of each run of prose lines in `page`.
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

/// The sentences of `text`, cut after `.`, `?` or `!` when a space and a
/// capital letter follow.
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

/// How many sentences of `page`'s prose are over [`MOST_WORDS`] words.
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
        assert!(
            read.iter().any(|name| name == page),
            "`{page}` is not read"
        );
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
