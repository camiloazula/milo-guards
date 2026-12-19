//! Checks that no crate or tool holds more hard-to-read comments than its ceiling.
//!
//! Two counts are kept per crate, over the comments of `crates/<name>/src`:
//! - sentences over 40 words, which no comment should hold;
//! - sentences over 30 words, past the guideline's limit.
//!
//! The counts of doc comment summaries, and of compressed sentences, are in
//! [`summaries`].
//!
//! One more count is kept for test and tool code: sentences over 30 words.
//! It is kept per folder: each crate's `tests` and `examples`, and each
//! package under `tools/`. A folder named `target` is not read.
//!
//! A count above its ceiling fails. Every ceiling is 0.
//!
//! The code of a frozen file is never changed, so its plain `//` comments are
//! not counted. Its doc comments (`///` and `//!`) may be rewritten, so they
//! are counted like any other. [`FROZEN`] lists the frozen files.
//!
//! A sentence is the text of a run of comment lines, cut where a full stop,
//! question mark or exclamation mark is followed by a space and a capital
//! letter. A run ends at a blank comment line. Each list item and each table
//! row starts a run of its own, since it is a case, not part of a sentence.
//! A sentence's length is its words, split at white space. Lines inside a
//! fenced code block of a comment, and a comment after code on the same line,
//! are not read.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::fs;
use std::path::{Path, PathBuf};

mod noun_phrases;
mod openers;
mod summaries;
mod test_and_tool_summaries;

/// The most words a comment sentence has before it is counted as too long.
const MOST_WORDS: usize = 40;

/// The most sentences over [`MOST_WORDS`] each crate may hold: 0 for every crate.
const CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The most words the guideline allows a comment sentence.
const GUIDELINE_WORDS: usize = 30;

/// The most sentences over [`GUIDELINE_WORDS`] each crate may hold.
///
/// Every ceiling is 0.
const GUIDELINE_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The most sentences over [`GUIDELINE_WORDS`] each test or tool folder may hold.
///
/// Every ceiling is 0. A folder is a crate's `tests` or `examples`, or a package under `tools/`.
const TEST_AND_TOOL_CEILINGS: [(&str, usize); 13] = [
    ("crates/code/tests", 0),
    ("crates/core/tests", 0),
    ("crates/file/tests", 0),
    ("crates/guards/tests", 0),
    ("crates/script/tests", 0),
    ("crates/secrets/tests", 0),
    ("crates/shell/examples", 0),
    ("crates/shell/tests", 0),
    ("crates/url/tests", 0),
    ("tools/fuzz", 0),
    ("tools/grammar-check", 0),
    ("tools/repo-check", 0),
    ("tools/testkit", 0),
];

/// The frozen files (or, ending in `/`, folders), by their path under the repository.
///
/// They hold the hand-written quote and heredoc lexers, whose code is not
/// touched. Their plain `//` comments are not counted, but their doc comments
/// are. The shell guard has three frozen lexers: the two `*_literals.rs` files
/// in `pre_parse_limits/`, and `posix/line_continuations.rs`. The root of
/// `pre_parse_limits` and its other files are not frozen.
const FROZEN: [&str; 4] = [
    "crates/shell/src/pre_parse_limits/posix_literals.rs",
    "crates/shell/src/pre_parse_limits/cmd_literals.rs",
    "crates/shell/src/posix/line_continuations.rs",
    "crates/code/src/pre_parse_scan/",
];

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns every `.rs` file under `dir`, but in a folder named `target`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if kind.is_dir() {
            if entry.file_name() == "target" {
                continue;
            }
            sources(&path, found)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// Whether `relative` is a frozen file or in a frozen folder.
///
/// The path is under the repository, with `/` for separators.
fn is_frozen(relative: &str) -> bool {
    FROZEN.iter().any(|frozen| {
        if frozen.ends_with('/') {
            relative.starts_with(frozen)
        } else {
            relative == *frozen
        }
    })
}

/// Returns `source` with each plain `//` comment line made blank.
///
/// Code and doc comments (`///` and `//!`) stay, so each doc comment still
/// has the item it documents. Every line keeps its place.
fn doc_comments_only(source: &str) -> String {
    let mut kept = String::with_capacity(source.len());
    for line in source.lines() {
        let trimmed = line.trim_start();
        let is_doc = (trimmed.starts_with("///") && !trimmed.starts_with("////"))
            || trimmed.starts_with("//!");
        if is_doc || !trimmed.starts_with("//") {
            kept.push_str(line);
        }
        kept.push('\n');
    }
    kept
}

/// Returns the text of each run of whole-line comments in `source`.
///
/// A blank comment line ends a run, and a list item or a table row starts
/// one. The lines of a fenced block are left out.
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
        } else if !fenced {
            if starts_a_case(body) {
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

/// Whether a comment line starts a list item or a table row.
///
/// A list item starts with `- `, `* ` or `1. `, and a table row with `| `.
fn starts_a_case(body: &str) -> bool {
    let numbered = body.split_once(". ").is_some_and(|(number, _)| {
        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
    });
    numbered || ["- ", "* ", "| "].iter().any(|mark| body.starts_with(mark))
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

/// Returns how many sentences of `source`'s comments are over `most` words.
fn long_sentences(source: &str, most: usize) -> usize {
    comment_runs(source)
        .iter()
        .flat_map(|run| {
            sentences(run)
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|sentence| sentence.split_whitespace().count() > most)
        .count()
}

/// Returns the sum of `count` over the files of `folder`.
///
/// The folder is a path under the repository, with `/` for separators.
///
/// Only the doc comments of a frozen file are read, as [`doc_comments_only`] keeps them.
fn count_of(root: &Path, folder: &str, count: impl Fn(&str) -> usize) -> Result<usize, String> {
    let mut files = Vec::new();
    sources(&root.join(folder), &mut files)?;
    let mut total = 0;
    for file in files {
        let relative = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        if is_frozen(&relative) {
            total += count(&doc_comments_only(&source));
        } else {
            total += count(&source);
        }
    }
    Ok(total)
}

/// Returns a line for each entry of `ceilings` with too many long sentences.
///
/// An entry has too many when its count of sentences over `most` words is above
/// its ceiling.
///
/// The function `folder` gives the folder an entry's name counts.
fn over_ceilings(
    root: &Path,
    ceilings: &[(&str, usize)],
    most: usize,
    folder: fn(&str) -> String,
) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for &(name, ceiling) in ceilings {
        let folder = folder(name);
        let count = count_of(root, &folder, |source| long_sentences(source, most))?;
        if count > ceiling {
            problems.push(format!(
                "{folder} has {count} comment sentences over {most} words, \
                 above its ceiling of {ceiling}: split the new one"
            ));
        }
    }
    Ok(problems)
}

#[test]
fn no_crate_holds_more_long_comment_sentences_than_its_ceiling() -> Result<(), String> {
    let problems = over_ceilings(&root(), &CEILINGS, MOST_WORDS, source_folder)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_crate_holds_more_sentences_past_the_guideline_than_its_ceiling() -> Result<(), String> {
    let problems = over_ceilings(&root(), &GUIDELINE_CEILINGS, GUIDELINE_WORDS, source_folder)?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_test_or_tool_folder_holds_more_sentences_past_the_guideline_than_its_ceiling(
) -> Result<(), String> {
    let problems = over_ceilings(
        &root(),
        &TEST_AND_TOOL_CEILINGS,
        GUIDELINE_WORDS,
        str::to_string,
    )?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// Returns the folder of `crates/<name>/src`, the code a crate's ceilings
/// count.
fn source_folder(name: &str) -> String {
    format!("crates/{name}/src")
}

/// Returns the folders under `parent` that hold a `Cargo.toml`, by name,
/// sorted.
fn packages(parent: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = fs::read_dir(parent)
        .map_err(|e| format!("cannot list {}: {e}", parent.display()))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(names)
}

/// Returns every test or tool folder, sorted.
///
/// These are each crate's `tests` and `examples`, and each package under
/// `tools/`.
fn test_and_tool_folders() -> Result<Vec<String>, String> {
    let root = root();
    let mut folders = Vec::new();
    for name in packages(&root.join("crates"))? {
        for part in ["tests", "examples"] {
            if root.join("crates").join(&name).join(part).is_dir() {
                folders.push(format!("crates/{name}/{part}"));
            }
        }
    }
    for name in packages(&root.join("tools"))? {
        folders.push(format!("tools/{name}"));
    }
    folders.sort();
    Ok(folders)
}

#[test]
fn every_test_and_tool_folder_has_a_ceiling() -> Result<(), String> {
    let named: Vec<&str> = TEST_AND_TOOL_CEILINGS
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(
        test_and_tool_folders()?,
        named,
        "TEST_AND_TOOL_CEILINGS names each crate's `tests` and `examples`, and each tool"
    );
    Ok(())
}

#[test]
fn every_crate_has_a_ceiling() -> Result<(), String> {
    let folders = packages(&root().join("crates"))?;
    let named: Vec<&str> = CEILINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(folders, named, "CEILINGS names each crate under `crates/`");
    let named: Vec<&str> = GUIDELINE_CEILINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        folders, named,
        "GUIDELINE_CEILINGS names each crate under `crates/`"
    );
    Ok(())
}

#[test]
fn a_sentence_is_long_only_past_forty_words() {
    let forty = "word ".repeat(40);
    let source = format!("/// {}.\n/// Short one.\n", forty.trim_end());
    assert_eq!(long_sentences(&source, MOST_WORDS), 0);
    let source = format!("/// {forty}more.\nfn f() {{}}\n");
    assert_eq!(long_sentences(&source, MOST_WORDS), 1);
}

#[test]
fn a_sentence_is_past_the_guideline_only_past_thirty_words() {
    let thirty = "word ".repeat(30);
    let source = format!("/// {}.\n/// Short one.\n", thirty.trim_end());
    assert_eq!(long_sentences(&source, GUIDELINE_WORDS), 0);
    let source = format!("/// {thirty}more.\nfn f() {{}}\n");
    assert_eq!(long_sentences(&source, GUIDELINE_WORDS), 1);
    assert_eq!(long_sentences(&source, MOST_WORDS), 0);
}

#[test]
fn comments_are_read_by_run_and_code_in_them_is_left_out() {
    let long = "word ".repeat(30);
    // A run is cut at a blank comment line: 30 + 30 words stay two sentences.
    let source = format!("// {long}\n//\n// {long}\n");
    assert_eq!(long_sentences(&source, MOST_WORDS), 0);
    // Without the blank line they join into one.
    let source = format!("// {long}\n// {long}\n");
    assert_eq!(long_sentences(&source, MOST_WORDS), 1);
    // A fenced block is not prose.
    let source = format!("/// ```\n/// {long} {long}\n/// ```\n");
    assert_eq!(long_sentences(&source, MOST_WORDS), 0);
    // Each list item and table row is read apart from the others.
    let item = "word ".repeat(25);
    let source = format!("/// - {item}\n/// - {item}\n/// | {item} |\n/// 1. {item}\n");
    assert_eq!(long_sentences(&source, MOST_WORDS), 0);
    // A trailing comment after code is not read.
    let source = format!("let x = 1; // {long} {long}\n");
    assert_eq!(long_sentences(&source, MOST_WORDS), 0);
}

#[test]
fn a_frozen_path_is_a_file_or_a_folder_of_the_list() {
    assert!(is_frozen(
        "crates/shell/src/pre_parse_limits/posix_literals.rs"
    ));
    assert!(!is_frozen("crates/shell/src/pre_parse_limits.rs"));
    assert!(is_frozen("crates/code/src/pre_parse_scan/ruby/heredoc.rs"));
    assert!(is_frozen("crates/code/src/pre_parse_scan/x.rs"));
    assert!(!is_frozen("crates/code/src/scanner.rs"));
    assert!(!is_frozen("crates/shell/src/posix/words.rs"));
}

#[test]
fn a_frozen_file_keeps_only_its_doc_comments() {
    let long = "word ".repeat(35);
    let source = format!("/// Doc.\nfn f() {{\n    // {long}\n}}\n//! Module.\n");
    assert_eq!(
        doc_comments_only(&source),
        "/// Doc.\nfn f() {\n\n}\n//! Module.\n"
    );
    assert_eq!(
        long_sentences(&doc_comments_only(&source), GUIDELINE_WORDS),
        0
    );
    let source = format!("/// {long}\nfn f() {{}}\n");
    assert_eq!(
        long_sentences(&doc_comments_only(&source), GUIDELINE_WORDS),
        1
    );
}

#[test]
fn every_frozen_path_exists() {
    let root = root();
    for frozen in FROZEN {
        assert!(
            root.join(frozen).exists(),
            "`{frozen}` in FROZEN does not exist: drop it, or name the file's new path"
        );
    }
}
