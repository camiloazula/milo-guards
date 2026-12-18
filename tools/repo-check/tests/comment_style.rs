//! Checks that no crate or tool holds more hard-to-read comments than its ceiling.
//!
//! Two counts are kept per crate, over the comments of `crates/<name>/src`:
//! - sentences over 40 words, which no comment should hold;
//! - sentences over 30 words, past the guideline's limit.
//!
//! Five more counts are kept per crate, over the same comments:
//! - doc comments without a short summary: their first sentence is over 15
//!   words, or they open with no sentence at all;
//! - doc comments whose summary runs on: their first paragraph, before a blank
//!   comment line, holds more than one sentence;
//! - doc comments whose summary uses a link as its verb: it opens with a link
//!   followed by "of" (``[`Self::write`] of a redirect``);
//! - compressed sentences: a link followed by at most five words, or a
//!   sentence that holds "is that one";
//! - doc comments whose summary is not a sentence with a verb, such as one
//!   that opens with "As [" or a link ([`verbless_summaries`] lists them).
//!
//! One more count is kept for test and tool code: sentences over 30 words.
//! It is kept per folder: each crate's `tests` and `examples`, and each
//! package under `tools/`. A folder named `target` is not read.
//!
//! A count above its ceiling fails. Every ceiling is 0 but the shell's count
//! of summaries with no verb, which only goes down. Frozen
//! files, whose comments stay as they are, are not counted. Frozen function
//! bodies inside files that are counted still are, so their comments count.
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

/// The most sentences over [`GUIDELINE_WORDS`] each crate may hold: 0 for every crate.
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

/// The files (or, ending in `/`, the folders) whose comments are not
/// counted, by their path under the repository.
///
/// They hold the hand-written quote and heredoc lexers, which are not
/// touched. The shell guard's frozen lexers are the two `*_literals.rs` files
/// in `pre_parse_limits/`. The module's root and its other files are counted.
const FROZEN: [&str; 4] = [
    "crates/shell/src/pre_parse_limits/posix_literals.rs",
    "crates/shell/src/pre_parse_limits/cmd_literals.rs",
    "crates/shell/src/posix/line_continuations.rs",
    "crates/code/src/pre_parse_scan/",
];

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Every `.rs` file under `dir`, but in a folder named `target`.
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

/// Whether a comment line starts a list item (`- `, `* `, `1. `) or a table
/// row (`| `).
fn starts_a_case(body: &str) -> bool {
    let numbered = body.split_once(". ").is_some_and(|(number, _)| {
        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
    });
    numbered || ["- ", "* ", "| "].iter().any(|mark| body.starts_with(mark))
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

/// How many sentences of `source`'s comments are over `most` words.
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

/// The sum of `count` over the files of `folder`, a path under the repository
/// with `/` for separators.
///
/// Frozen files are not counted.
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
        if is_frozen(&relative) {
            continue;
        }
        let source = fs::read_to_string(&file)
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        total += count(&source);
    }
    Ok(total)
}

/// The entries of `ceilings` whose count of sentences over `most` words is
/// above their ceiling, each as a line that says so.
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

/// The folder of `crates/<name>/src`, the code a crate's ceilings count.
fn source_folder(name: &str) -> String {
    format!("crates/{name}/src")
}

/// The folders under `parent` that hold a `Cargo.toml`, by name, sorted.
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

#[test]
fn every_test_and_tool_folder_has_a_ceiling() -> Result<(), String> {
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
    let named: Vec<&str> = TEST_AND_TOOL_CEILINGS
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(
        folders, named,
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
fn every_frozen_path_exists() {
    let root = root();
    for frozen in FROZEN {
        assert!(
            root.join(frozen).exists(),
            "`{frozen}` in FROZEN does not exist: drop it, or name the file's new path"
        );
    }
}

/// The most words the guideline allows the summary of a doc comment.
const SUMMARY_WORDS: usize = 15;

/// The most doc comments each crate may hold without a short summary.
///
/// A doc comment is a block of `///` lines or of `//!` lines. It lacks a short
/// summary when its first sentence is over [`SUMMARY_WORDS`] words, or when it
/// opens with no sentence at all. Every ceiling is 0.
const SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The most compressed comment sentences each crate may hold.
///
/// [`compressed_sentences`] says which sentences are compressed. Every
/// ceiling is 0.
const COMPRESSED_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The most doc comments each crate may hold whose summary runs into more text.
///
/// [`run_on_summaries`] says which doc comments those are. Every ceiling is 0.
const RUN_ON_SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The most doc comments each crate may hold whose summary uses a link as its verb.
///
/// [`link_as_verb_summaries`] says which doc comments those are. Every
/// ceiling is 0.
const LINK_AS_VERB_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 0),
    ("url", 0),
];

/// The most doc comments each crate may hold whose summary has no verb.
///
/// [`verbless_summaries`] says which doc comments those are. Every crate's
/// ceiling but the shell's is 0.
const VERBLESS_SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 372),
    ("url", 0),
];

/// The most words of a sentence that starts with a link and is still
/// compressed: one that short rarely names what it says of the link.
const MOST_LINK_WORDS: usize = 6;

/// A doc comment: the text of its lines, and the item it documents.
struct DocBlock<'a> {
    /// Each line's text, with the marker and the white space around it removed.
    lines: Vec<&'a str>,
    /// The first line of code after a `///` comment, past attributes.
    ///
    /// It is "" for a `//!` comment, or when no code follows.
    item: &'a str,
}

/// Returns the doc comments of `source`, each with the item it documents.
///
/// A doc comment is a run of lines that all start with `///`, or all with
/// `//!`. A line that starts with `////` is a plain comment, so it ends a run.
fn doc_blocks(source: &str) -> Vec<DocBlock<'_>> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut marker = "";
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let found = ["///", "//!"]
            .into_iter()
            .find(|mark| trimmed.starts_with(mark) && !trimmed.starts_with("////"));
        match found {
            Some(mark) if mark == marker || current.is_empty() => {
                marker = mark;
                current.push(trimmed[mark.len()..].trim());
            }
            Some(mark) => {
                let item = if marker == "///" { trimmed } else { "" };
                blocks.push(DocBlock {
                    lines: std::mem::take(&mut current),
                    item,
                });
                marker = mark;
                current.push(trimmed[mark.len()..].trim());
            }
            None if !current.is_empty() => {
                let item = if marker == "///" {
                    item_from(&lines[index..])
                } else {
                    ""
                };
                blocks.push(DocBlock {
                    lines: std::mem::take(&mut current),
                    item,
                });
            }
            None => {}
        }
    }
    if !current.is_empty() {
        blocks.push(DocBlock {
            lines: current,
            item: "",
        });
    }
    blocks
}

/// Returns the first line of `lines` that is code, past blank lines and attributes.
///
/// It is "" when there is none. An attribute may run over lines, `#[allow(`
/// to `)]`.
fn item_from<'a>(lines: &[&'a str]) -> &'a str {
    let mut in_attribute = false;
    for line in lines {
        let trimmed = line.trim();
        if in_attribute || trimmed.starts_with("#[") {
            in_attribute = !trimmed.ends_with(']');
        } else if !trimmed.is_empty() {
            return trimmed;
        }
    }
    ""
}

/// The first paragraph of a doc comment, or `None` when it opens with no prose.
///
/// The first paragraph is the lines before the first blank line, list item,
/// table row or fenced block. A comment that opens with one of those, or with
/// a heading, has no first paragraph of prose.
fn first_paragraph(block: &[&str]) -> Option<String> {
    let opens_with_prose = block.first().is_some_and(|first| {
        !first.is_empty()
            && !first.starts_with("```")
            && !first.starts_with('#')
            && !starts_a_case(first)
    });
    if !opens_with_prose {
        return None;
    }
    let paragraph: Vec<&str> = block
        .iter()
        .enumerate()
        .take_while(|&(at, line)| {
            !line.is_empty() && !line.starts_with("```") && (at == 0 || !starts_a_case(line))
        })
        .map(|(_, line)| *line)
        .collect();
    Some(paragraph.join(" "))
}

/// The first sentence of a doc comment, or `None` when it opens with no
/// sentence.
///
/// The summary is cut from the first paragraph, as [`first_paragraph`] reads
/// it.
fn summary(block: &[&str]) -> Option<String> {
    let text = first_paragraph(block)?;
    sentences(&text)
        .first()
        .map(|sentence| (*sentence).to_string())
}

/// How many doc comments of `source` lack a short summary: their first
/// sentence is over [`SUMMARY_WORDS`] words, or they open with none.
fn long_summaries(source: &str) -> usize {
    doc_blocks(source)
        .iter()
        .filter(|block| {
            summary(&block.lines)
                .is_none_or(|sentence| sentence.split_whitespace().count() > SUMMARY_WORDS)
        })
        .count()
}

/// How many doc comments of `source` run their summary into more sentences.
///
/// The guideline puts the summary alone in the first paragraph, and the
/// details after a blank comment line. A first paragraph of two sentences runs
/// the summary into its details. A sentence that starts with a link counts as
/// a sentence of its own, as [`cut_before_links`] cuts it.
fn run_on_summaries(source: &str) -> usize {
    doc_blocks(source)
        .iter()
        .filter_map(|block| first_paragraph(&block.lines))
        .filter(|text| {
            let parts: usize = sentences(text)
                .into_iter()
                .map(|sentence| cut_before_links(sentence).len())
                .sum();
            parts > 1
        })
        .count()
}

/// How many doc comments of `source` open with a link followed by "of".
///
/// An example is ``[`Self::write`] of a redirect``. The summary has no verb:
/// the reader must guess that it means "runs `write` for a redirect". A comma
/// between the link and "of" counts too.
fn link_as_verb_summaries(source: &str) -> usize {
    doc_blocks(source)
        .iter()
        .filter_map(|block| summary(&block.lines))
        .filter(|sentence| uses_link_as_verb(sentence))
        .count()
}

/// Whether `sentence` opens with a link, then "of", as [`link_as_verb_summaries`] says.
fn uses_link_as_verb(sentence: &str) -> bool {
    let Some(rest) = sentence.strip_prefix('[') else {
        return false;
    };
    let Some((_, rest)) = rest.split_once(']') else {
        return false;
    };
    let rest = match rest.strip_prefix('(') {
        Some(target) => target.split_once(')').map_or("", |(_, after)| after),
        None => rest,
    };
    let rest = rest.strip_prefix(',').unwrap_or(rest);
    rest.starts_with(" of ")
}

/// Counts the doc comments of `source` whose summary is not a sentence with a verb.
///
/// A summary has no verb when it opens with one of these:
/// - "As [", such as "As [`place`], for a write";
/// - a link, such as "[`read`] `code` in `language`", unless it is a link
///   reference definition, `[name]: target`;
/// - "More of", "That is" or "Also whether";
/// - an example: a quotation mark, a code span and then a colon, "For
///   example", "E.g." or "Such as";
/// - a code span, on a function, such as "`text` single-quoted".
///
/// Each of these names a thing where the summary should say what the item
/// is, does or returns.
fn verbless_summaries(source: &str) -> usize {
    doc_blocks(source)
        .iter()
        .filter(|block| {
            summary(&block.lines).is_some_and(|sentence| {
                opens_without_a_verb(&sentence)
                    || documents_a_function(block.item) && sentence.starts_with('`')
            })
        })
        .count()
}

/// Whether `sentence` opens as no sentence with a verb does, on any item.
///
/// [`verbless_summaries`] lists the openings.
fn opens_without_a_verb(sentence: &str) -> bool {
    let definition = sentence
        .split_once("]: ")
        .is_some_and(|(_, target)| !target.trim().contains(' '));
    let bare_link = sentence.starts_with('[') && !definition;
    let example = sentence.starts_with(['"', '\'', '“'])
        || sentence
            .strip_prefix('`')
            .and_then(|rest| rest.split_once('`'))
            .is_some_and(|(_, after)| after.starts_with(':'));
    let openings = [
        "As [",
        "More of",
        "That is",
        "Also whether",
        "For example",
        "E.g.",
        "Such as",
    ];
    bare_link || example || openings.iter().any(|opening| sentence.starts_with(opening))
}

/// Whether `item`, the first line of code after a doc comment, declares a function.
fn documents_a_function(item: &str) -> bool {
    let code = item.split_once("//").map_or(item, |(code, _)| code);
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "fn")
}

/// How many comment sentences of `source` are compressed past easy reading.
///
/// A sentence is compressed in two cases:
/// - It starts with a link and has at most [`MOST_LINK_WORDS`] words. An
///   example is ``[`split_on`] a host with no drives``. It has no verb, so the
///   reader must guess what it says of the link.
/// - It holds "is that one", which points back at something the reader must
///   find. An example is "the same finding is that one".
///
/// A link reference definition, such as ``[`Place`]: core::Place``, is not a
/// sentence.
fn compressed_sentences(source: &str) -> usize {
    comment_runs(source)
        .iter()
        .flat_map(|run| {
            sentences(run)
                .into_iter()
                .flat_map(cut_before_links)
                .collect::<Vec<_>>()
        })
        .filter(|sentence| is_compressed(sentence))
        .count()
}

/// The parts of `sentence`, cut where a full stop and a space come before a
/// link.
///
/// [`sentences`] cuts only before a capital letter, so a sentence that starts
/// with a link stays joined to the one before it. This cuts it off.
fn cut_before_links(sentence: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = sentence;
    while let Some(at) = rest.find(". [") {
        parts.push(rest[..=at].to_string());
        rest = &rest[at + 2..];
    }
    parts.push(rest.to_string());
    parts
}

/// Whether one sentence is compressed, as [`compressed_sentences`] says.
fn is_compressed(sentence: &str) -> bool {
    let short_link = sentence.starts_with('[')
        && !is_link_definition(sentence)
        && sentence.split_whitespace().count() <= MOST_LINK_WORDS;
    short_link || sentence.to_lowercase().contains("is that one")
}

/// Whether `text` is a link reference definition, `[name]: target`.
fn is_link_definition(text: &str) -> bool {
    text.split_once(']')
        .is_some_and(|(_, rest)| rest.starts_with(':'))
}

/// The entries of `ceilings` whose count, by `count` over the crate's `src`,
/// is above their ceiling, each as a line that says so and what to do.
fn over_source_ceilings(
    ceilings: &[(&str, usize)],
    count: fn(&str) -> usize,
    what: &str,
) -> Result<Vec<String>, String> {
    let root = root();
    let mut problems = Vec::new();
    for &(name, ceiling) in ceilings {
        let folder = source_folder(name);
        let found = count_of(&root, &folder, count)?;
        if found > ceiling {
            problems.push(format!(
                "{folder} has {found} {what}, above its ceiling of {ceiling}"
            ));
        }
    }
    Ok(problems)
}

#[test]
fn no_crate_holds_more_doc_comments_without_a_short_summary_than_its_ceiling() -> Result<(), String>
{
    let problems = over_source_ceilings(
        &SUMMARY_CEILINGS,
        long_summaries,
        "doc comments whose summary is missing or over 15 words: \
         open the new one with a short sentence of what the item is or does",
    )?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_crate_holds_more_compressed_sentences_than_its_ceiling() -> Result<(), String> {
    let problems = over_source_ceilings(
        &COMPRESSED_CEILINGS,
        compressed_sentences,
        "compressed comment sentences (a link and at most 5 more words, or \
         \"is that one\"): give the new one a subject, a verb and an object",
    )?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_crate_holds_more_doc_comments_whose_summary_runs_on_than_its_ceiling() -> Result<(), String> {
    let problems = over_source_ceilings(
        &RUN_ON_SUMMARY_CEILINGS,
        run_on_summaries,
        "doc comments with more than one sentence before the first blank line: \
         put a blank `///` or `//!` line after the new one's summary",
    )?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_crate_holds_more_doc_comments_that_use_a_link_as_a_verb_than_its_ceiling(
) -> Result<(), String> {
    let problems = over_source_ceilings(
        &LINK_AS_VERB_CEILINGS,
        link_as_verb_summaries,
        "doc comments whose summary is a link followed by \"of\": \
         give the new one a verb, such as \"Runs [`x`] for …\"",
    )?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn no_crate_holds_more_doc_comments_whose_summary_has_no_verb_than_its_ceiling(
) -> Result<(), String> {
    let problems = over_source_ceilings(
        &VERBLESS_SUMMARY_CEILINGS,
        verbless_summaries,
        "doc comments whose summary is not a sentence with a verb (it opens with \"As [\", \
         a link, an example, \"More of\", \"That is\", \"Also whether\", or a code span on a \
         function): say what the new one is, does or returns, such as \"Returns …\"",
    )?;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn every_crate_has_a_ceiling_for_each_summary_count() -> Result<(), String> {
    let folders = packages(&root().join("crates"))?;
    for (table, ceilings) in [
        ("SUMMARY_CEILINGS", &SUMMARY_CEILINGS),
        ("COMPRESSED_CEILINGS", &COMPRESSED_CEILINGS),
        ("RUN_ON_SUMMARY_CEILINGS", &RUN_ON_SUMMARY_CEILINGS),
        ("LINK_AS_VERB_CEILINGS", &LINK_AS_VERB_CEILINGS),
        ("VERBLESS_SUMMARY_CEILINGS", &VERBLESS_SUMMARY_CEILINGS),
    ] {
        let named: Vec<&str> = ceilings.iter().map(|(name, _)| *name).collect();
        assert_eq!(folders, named, "{table} names each crate under `crates/`");
    }
    Ok(())
}

#[test]
fn a_summary_is_short_only_up_to_fifteen_words() {
    let fifteen = "word ".repeat(15);
    let source = format!(
        "/// {}.\n///\n/// {fifteen}{fifteen}.\n",
        fifteen.trim_end()
    );
    assert_eq!(long_summaries(&source), 0);
    let source = format!("/// {fifteen}more.\nfn f() {{}}\n");
    assert_eq!(long_summaries(&source), 1);
    // A summary may wrap over lines: it is the first sentence of them.
    let eight = "word ".repeat(8);
    let source = format!("/// {eight}\n/// {eight}.\n");
    assert_eq!(long_summaries(&source), 1);
    let source = format!("/// {}. Then\n/// {eight}{eight}.\n", eight.trim_end());
    assert_eq!(long_summaries(&source), 0);
}

#[test]
fn a_doc_comment_that_opens_with_no_sentence_has_no_summary() {
    assert_eq!(long_summaries("/// - a case.\n/// - another.\n"), 1);
    assert_eq!(long_summaries("/// ```\n/// code\n/// ```\n"), 1);
    assert_eq!(long_summaries("/// # Errors\n///\n/// When.\n"), 1);
    assert_eq!(long_summaries("///\n/// Late.\n"), 1);
    // A list after the summary is not part of it.
    let item = "word ".repeat(20);
    assert_eq!(long_summaries(&format!("/// Cases:\n/// - {item}\n")), 0);
}

#[test]
fn doc_comments_are_blocks_of_one_marker() {
    let source =
        "//! Module.\n/// Item.\nfn f() {}\n/// One.\n/// Two.\n//// Not a doc.\n// Plain.\n";
    let blocks = doc_blocks(source);
    let lines: Vec<&[&str]> = blocks.iter().map(|block| block.lines.as_slice()).collect();
    assert_eq!(lines, [&["Module."][..], &["Item."], &["One.", "Two."]]);
    let items: Vec<&str> = blocks.iter().map(|block| block.item).collect();
    assert_eq!(items, ["", "fn f() {}", "//// Not a doc."]);
}

#[test]
fn a_short_sentence_that_opens_with_a_link_or_points_back_is_compressed() {
    assert!(is_compressed("[`split_on`] a host with no drives."));
    assert!(is_compressed(
        "From another folder, the same finding is that one."
    ));
    assert!(!is_compressed(
        "[`split_on`] splits a line for a host with no drives."
    ));
    assert!(!is_compressed("[`Place`]: core::Place"));
    assert!(!is_compressed("See [`split_on`]."));
    let source = "/// Splits it.\n/// [`split_on`] a host.\n/// [`Place`]: x\n";
    assert_eq!(compressed_sentences(source), 1);
}

#[test]
fn a_summary_runs_on_when_a_second_sentence_follows_it_before_a_blank_line() {
    assert_eq!(run_on_summaries("/// Splits it.\n///\n/// Then more.\n"), 0);
    assert_eq!(run_on_summaries("/// Splits it. Then more.\n"), 1);
    assert_eq!(run_on_summaries("/// Splits it.\n/// Then more.\n"), 1);
    assert_eq!(
        run_on_summaries("/// Splits it.\n/// [`split_on`] reads it.\n"),
        1
    );
    // A summary may wrap over lines, and a list may follow it.
    assert_eq!(run_on_summaries("/// Splits it\n/// in two.\n"), 0);
    assert_eq!(run_on_summaries("/// Cases:\n/// - one.\n/// - Two.\n"), 0);
    // A comment that opens with no prose has no summary to run on.
    assert_eq!(run_on_summaries("/// - One. Two.\n"), 0);
}

#[test]
fn a_summary_that_opens_with_a_link_then_of_uses_the_link_as_a_verb() {
    assert!(uses_link_as_verb("[`Self::write`], of a redirect."));
    assert!(uses_link_as_verb("[`fetch_args`] of `rclone`: its verbs."));
    assert!(uses_link_as_verb("[`holds`](Self::holds) of one place."));
    assert!(!uses_link_as_verb("[`split_on`] splits a line."));
    assert!(!uses_link_as_verb("Runs [`write`] of a redirect."));
    assert!(!uses_link_as_verb("[`Place`]: core::Place"));
    let source = "/// [`write`] of a file.\nfn f() {}\n/// Runs [`write`].\nfn g() {}\n";
    assert_eq!(link_as_verb_summaries(source), 1);
}

#[test]
fn a_summary_that_opens_with_a_link_an_example_or_a_code_span_on_a_function_has_no_verb() {
    for opening in [
        "/// As [`place`], for a write.\nconst X: u8 = 0;\n",
        "/// [`read`] `code` in `language`.\nfn f() {}\n",
        "/// [`parses`]: whether `code` parses.\nfn f() {}\n",
        "/// More of them, by their whole name.\nconst X: u8 = 0;\n",
        "/// That is the folder.\nconst X: u8 = 0;\n",
        "/// Also whether it reads.\nconst X: u8 = 0;\n",
        "/// `os.open(path, flags)`: a read.\nconst X: u8 = 0;\n",
        "/// \"rm -rf\" removes a tree.\nconst X: u8 = 0;\n",
        "/// `text` single-quoted.\n#[must_use]\npub(crate) fn quoted() {}\n",
    ] {
        assert_eq!(verbless_summaries(opening), 1, "{opening}");
    }
    for sentence in [
        "/// Returns [`read`] for `code`.\nfn f() {}\n",
        "/// `X` is the most words.\nconst X: u8 = 0;\n",
        "/// `Some` when it reads.\nstruct Effect;\n",
        "/// [`Place`]: core::Place\nfn f() {}\n",
        "//! `x` holds the module.\nfn f() {}\n",
    ] {
        assert_eq!(verbless_summaries(sentence), 0, "{sentence}");
    }
}
