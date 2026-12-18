//! The counts of doc comment summaries and of compressed sentences, per crate.
//!
//! Six counts are kept per crate, over the doc comments of `crates/<name>/src`:
//! - doc comments without a short summary: their first sentence is over 15
//!   words, or they open with no sentence at all;
//! - doc comments whose summary runs on: their first paragraph, before a blank
//!   comment line, holds more than one sentence;
//! - doc comments whose summary uses a link as its verb: it opens with a link
//!   followed by "of" (``[`Self::write`] of a redirect``);
//! - compressed sentences: a link followed by at most five words, or a
//!   sentence that holds "is that one";
//! - doc comments whose summary is not a sentence with a verb, such as one
//!   that opens with "As [" or a link ([`verbless_summaries`] lists them);
//! - function doc comments whose summary is an imperative, such as "Read the
//!   word" for "Reads the word" ([`imperative_summaries`] says which).

use super::{comment_runs, count_of, packages, root, sentences, source_folder, starts_a_case};

/// The most words the guideline allows the summary of a doc comment.
const SUMMARY_WORDS: usize = 15;

/// The most doc comments each crate may hold without a short summary.
///
/// A doc comment is a block of `///` lines or of `//!` lines. It lacks a short
/// summary when its first sentence is over [`SUMMARY_WORDS`] words, or when it
/// opens with no sentence at all. Every ceiling is 0 but the shell's, which
/// counts the doc comments of its frozen files and only goes down.
const SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 25),
    ("url", 0),
];

/// The most compressed comment sentences each crate may hold.
///
/// [`compressed_sentences`] says which sentences are compressed. Every
/// ceiling is 0 but the shell's, which counts the doc comments of its frozen
/// files and only goes down.
const COMPRESSED_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 1),
    ("url", 0),
];

/// The most doc comments each crate may hold whose summary runs into more text.
///
/// [`run_on_summaries`] says which doc comments those are. Every ceiling is 0
/// but the shell's, which counts the doc comments of its frozen files and
/// only goes down.
const RUN_ON_SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 6),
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
/// [`verbless_summaries`] says which doc comments those are. Every ceiling is
/// 0 but the shell's, which counts the doc comments of its frozen files and
/// only goes down.
const VERBLESS_SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", 5),
    ("url", 0),
];

/// The most function doc comments each crate may hold whose summary is an imperative.
///
/// [`imperative_summaries`] says which doc comments those are. Every crate's
/// ceiling but the shell's is 0, and the shell's only goes down.
const IMPERATIVE_SUMMARY_CEILINGS: [(&str, usize); 8] = [
    ("code", 0),
    ("core", 0),
    ("file", 0),
    ("guards", 0),
    ("script", 0),
    ("secrets", 0),
    ("shell", SHELL_IMPERATIVES),
    ("url", 0),
];

/// The shell crate's ceiling of imperative summaries.
const SHELL_IMPERATIVES: usize = 724;

/// The words that open a function's summary, end in no "s", and are not verbs.
///
/// Each is a word that opens a noun phrase or a question ("The", "Whether"),
/// or a name ("Python"). [`opens_with_an_imperative`] reads every other such
/// word as a bare verb.
const NOT_VERBS: [&str; 38] = [
    "A",
    "After",
    "An",
    "Arithmetic",
    "Both",
    "Code",
    "Each",
    "Eight",
    "Either",
    "Every",
    "Everything",
    "For",
    "Git",
    "How",
    "Long",
    "Many",
    "No",
    "Nothing",
    "On",
    "One",
    "Packing",
    "Perl",
    "PowerShell",
    "Python",
    "Ruby",
    "Shannon",
    "Some",
    "Text",
    "The",
    "These",
    "Upper",
    "What",
    "When",
    "Where",
    "Whether",
    "Which",
    "Who",
    "Why",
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

/// Counts the function doc comments of `source` whose summary opens with a bare verb.
///
/// GUIDELINES puts a function's summary in the third person: "Reads the
/// word", never "Read the word". A summary counts when its first word is a
/// capitalised word that does not end in "s" and is not in [`NOT_VERBS`].
fn imperative_summaries(source: &str) -> usize {
    doc_blocks(source)
        .iter()
        .filter(|block| documents_a_function(block.item))
        .filter_map(|block| summary(&block.lines))
        .filter(|sentence| opens_with_an_imperative(sentence))
        .count()
}

/// Whether `sentence` opens with a bare verb, as [`imperative_summaries`] says.
///
/// The first word is the letters before the first other character. It counts
/// only when a space, a comma, a full stop or the end follows it, so
/// "Windows' drives" and "`x`" do not count.
fn opens_with_an_imperative(sentence: &str) -> bool {
    let end = sentence
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(sentence.len());
    let (word, rest) = sentence.split_at(end);
    let capitalised = word.starts_with(|c: char| c.is_ascii_uppercase())
        && word[1..].bytes().all(|b| b.is_ascii_lowercase());
    capitalised
        && word.len() > 1
        && (rest.is_empty() || rest.starts_with([' ', ',', '.']))
        && !word.ends_with('s')
        && !NOT_VERBS.contains(&word)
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
fn no_crate_holds_more_imperative_summaries_than_its_ceiling() -> Result<(), String> {
    let problems = over_source_ceilings(
        &IMPERATIVE_SUMMARY_CEILINGS,
        imperative_summaries,
        "function doc comments whose summary opens with a bare verb, such as \"Read\": \
         put the new one in the third person, such as \"Reads …\"",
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
        ("IMPERATIVE_SUMMARY_CEILINGS", &IMPERATIVE_SUMMARY_CEILINGS),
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

#[test]
fn a_function_summary_that_opens_with_a_bare_verb_is_imperative() {
    for summary in [
        "/// Read the word.\nfn f() {}\n",
        "/// Note that it ran, once.\npub(crate) fn note() {}\n",
        "/// Go `count` levels deeper.\nfn f() {}\n",
        "/// Run.\nfn f() {}\n",
    ] {
        assert_eq!(imperative_summaries(summary), 1, "{summary}");
    }
    for summary in [
        "/// Reads the word.\nfn f() {}\n",
        "/// The word it reads.\nfn f() {}\n",
        "/// Whether it reads.\nfn f() {}\n",
        "/// Python's `exec`.\nfn f() {}\n",
        "/// Windows' drives.\nfn f() {}\n",
        "/// `text` quoted.\nfn f() {}\n",
        "/// Read the word.\nconst X: u8 = 0;\n",
        "/// I/O is refused.\nfn f() {}\n",
    ] {
        assert_eq!(imperative_summaries(summary), 0, "{summary}");
    }
}
