//! No more comment sentences over 40 words than each crate holds today.
//!
//! The count is per crate, over the comments of `crates/<name>/src`. A
//! count above its ceiling fails. A pull request that shortens comments
//! lowers the ceiling to its new count, so the limit only goes down. The
//! frozen lexer files, whose comments stay as they are, are not counted.
//!
//! A sentence is the text of a run of comment lines, cut where a full stop,
//! question mark or exclamation mark is followed by a space and a capital
//! letter, at a blank comment line, and before a list item. Its length is
//! its words, split at white space. These are not read: lines inside a
//! fenced code block of a comment, the rows of a table, and a comment after
//! code on the same line.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::{Path, PathBuf};

/// The most words a comment sentence has before it is counted.
const MOST_WORDS: usize = 40;

/// The most sentences over [`MOST_WORDS`] each crate may hold: the count of
/// today. Lower a ceiling when a change brings its count down.
const CEILINGS: [(&str, usize); 8] = [
    ("code", 33),
    ("core", 140),
    ("file", 7),
    ("guards", 5),
    ("script", 30),
    ("secrets", 21),
    ("shell", 1162),
    ("url", 15),
];

/// The files (or, ending in `/`, the folders) whose comments are not
/// counted, by their path under the repository. They hold the hand-written
/// quote and heredoc lexers, which are not touched, and the names they have
/// after the renames that move them.
const FROZEN: [&str; 6] = [
    "crates/shell/src/tangled.rs",
    "crates/shell/src/pre_parse_limits.rs",
    "crates/shell/src/posix/join.rs",
    "crates/shell/src/posix/line_continuations.rs",
    "crates/code/src/scan/",
    "crates/code/src/pre_parse_scan/",
];

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Every `.rs` file under `dir`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if kind.is_dir() {
            sources(&path, found)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// Whether `relative`, a path under the repository with `/` for separators,
/// is a frozen file or in a frozen folder.
fn is_frozen(relative: &str) -> bool {
    FROZEN.iter().any(|frozen| {
        if frozen.ends_with('/') {
            relative.starts_with(frozen)
        } else {
            relative == *frozen
        }
    })
}

/// The text of each run of whole-line comments in `source`.
///
/// A blank comment line ends a run, and so does the start of a list item
/// (`- `, `* ` or a number and `. `). The lines of a fenced block and the
/// rows of a table (lines that start with `|`) are left out.
fn comment_runs(source: &str) -> Vec<String> {
    let mut runs = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut fenced = false;
    for line in source.lines() {
        let trimmed = line.trim_start();
        let body = ["///", "//!", "//"]
            .iter()
            .find_map(|marker| trimmed.strip_prefix(marker));
        let Some(body) = body else {
            runs.push(current.join(" "));
            current.clear();
            fenced = false;
            continue;
        };
        let body = body.trim();
        if body.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if body.is_empty() {
            runs.push(current.join(" "));
            current.clear();
        } else if body.starts_with('|') {
            runs.push(current.join(" "));
            current.clear();
        } else if !fenced {
            if is_list_item(body) {
                runs.push(current.join(" "));
                current.clear();
            }
            current.push(body);
        }
    }
    runs.push(current.join(" "));
    runs.retain(|run| !run.is_empty());
    runs
}

/// Whether a comment line starts a list item: `- `, `* `, or a number and
/// `. ` (`2. `).
fn is_list_item(body: &str) -> bool {
    let unnumbered = body.trim_start_matches(|c: char| c.is_ascii_digit());
    body.starts_with("- ")
        || body.starts_with("* ")
        || (unnumbered.len() < body.len() && unnumbered.starts_with(". "))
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

/// How many sentences of `source`'s comments are over [`MOST_WORDS`] words.
fn long_sentences(source: &str) -> usize {
    comment_runs(source)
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

/// The count of long comment sentences in `crates/<name>/src`.
fn count_of(root: &Path, name: &str) -> Result<usize, String> {
    let mut files = Vec::new();
    sources(&root.join("crates").join(name).join("src"), &mut files)?;
    let mut total = 0;
    for file in files {
        let relative = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if is_frozen(&relative) {
            continue;
        }
        let source = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        total += long_sentences(&source);
    }
    Ok(total)
}

#[test]
fn no_crate_holds_more_long_comment_sentences_than_its_ceiling() -> Result<(), String> {
    let root = root();
    let mut problems = Vec::new();
    for (name, ceiling) in CEILINGS {
        let count = count_of(&root, name)?;
        if count > ceiling {
            problems.push(format!(
                "crates/{name} has {count} comment sentences over {MOST_WORDS} words, \
                 above its ceiling of {ceiling}: split the new one"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn every_crate_has_a_ceiling() -> Result<(), String> {
    let root = root();
    let mut folders: Vec<String> = fs::read_dir(root.join("crates"))
        .map_err(|e| format!("cannot list crates: {e}"))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    folders.sort();
    let named: Vec<&str> = CEILINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(folders, named, "CEILINGS names each crate under `crates/`");
    Ok(())
}

#[test]
fn a_sentence_is_long_only_past_forty_words() {
    let forty = "word ".repeat(40);
    let source = format!("/// {}.\n/// Short one.\n", forty.trim_end());
    assert_eq!(long_sentences(&source), 0);
    let source = format!("/// {forty}more.\nfn f() {{}}\n");
    assert_eq!(long_sentences(&source), 1);
}

#[test]
fn comments_are_read_by_run_and_code_in_them_is_left_out() {
    let long = "word ".repeat(30);
    // A run is cut at a blank comment line: 30 + 30 words stay two sentences.
    let source = format!("// {long}\n//\n// {long}\n");
    assert_eq!(long_sentences(&source), 0);
    // Without the blank line they join into one.
    let source = format!("// {long}\n// {long}\n");
    assert_eq!(long_sentences(&source), 1);
    // A fenced block is not prose.
    let source = format!("/// ```\n/// {long} {long}\n/// ```\n");
    assert_eq!(long_sentences(&source), 0);
    // A table row is not prose.
    let source = format!("//! | {long} |\n//! | {long} |\n");
    assert_eq!(long_sentences(&source), 0);
    // Each list item starts a run of its own.
    let source = format!("/// {long}\n/// - {long}\n/// - {long}\n");
    assert_eq!(long_sentences(&source), 0);
    let source = format!("//! 1. {long}\n//! 2. {long}\n");
    assert_eq!(long_sentences(&source), 0);
    // A trailing comment after code is not read.
    let source = format!("let x = 1; // {long} {long}\n");
    assert_eq!(long_sentences(&source), 0);
}

#[test]
fn a_frozen_path_is_a_file_or_a_folder_of_the_list() {
    assert!(is_frozen("crates/shell/src/tangled.rs"));
    assert!(is_frozen("crates/code/src/scan/ruby/heredoc.rs"));
    assert!(is_frozen("crates/code/src/pre_parse_scan/x.rs"));
    assert!(!is_frozen("crates/code/src/scanner.rs"));
    assert!(!is_frozen("crates/shell/src/posix/words.rs"));
}
