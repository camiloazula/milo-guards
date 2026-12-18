//! The encoding a piece of Python code declares for itself (PEP 263).

use super::translate_newlines;

/// Encodings whose all-ASCII bytes decode to the same text as UTF-8.
///
/// The reader always reads UTF-8. UTF-7, UTF-16 and 32, EBCDIC and the stateful
/// East Asian encodings are not among them (`+AGk-` is an `i` in UTF-7).
pub(super) const ASCII_ENCODINGS: [&str; 14] = [
    "ascii",
    "us-ascii",
    "646",
    "latin-1",
    "latin1",
    "latin",
    "l1",
    "iso-8859-1",
    "iso8859-1",
    "8859",
    "iso-latin-1",
    "cp819",
    "windows-1252",
    "cp1252",
];

/// Returns the encoding a PEP 263 line in the first two lines of `code` names.
///
/// Such a line is `# coding: NAME` or `# -*- coding=NAME -*-`. The name is
/// lower-cased, with `_` as `-`.
pub(super) fn coding_declared(code: &str) -> Option<String> {
    let translated = translate_newlines(code);
    translated.lines().take(2).find_map(|line| {
        let comment = line
            .trim_start_matches([' ', '\t', '\x0c'])
            .strip_prefix('#')?;
        // The first `coding:` or `coding=` that is followed by a name.
        comment.match_indices("coding").find_map(|(at, word)| {
            let rest = comment[at + word.len()..].strip_prefix([':', '='])?;
            let name: String = rest
                .trim_start_matches([' ', '\t'])
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            (!name.is_empty()).then(|| name.to_lowercase().replace('_', "-"))
        })
    })
}

/// Whether a coding declaration in `code` makes Python decode it differently.
///
/// Python honours the declaration, and the text it decodes to is not what the
/// reader sees.
///
/// Python honours one when it reads `code` as bytes: from its input, or the
/// bytes literal given to `exec`, `eval` or `compile`. The reader always
/// reads the text as UTF-8. UTF-8 itself, and the ASCII-compatible encodings
/// for a text that is all ASCII, read the same.
pub(crate) fn declares_other_encoding(code: &str) -> bool {
    let Some(name) = coding_declared(code) else {
        return false;
    };
    let utf8 = name == "utf-8" || name == "utf8" || name.starts_with("utf-8-");
    !(utf8 || (code.is_ascii() && ASCII_ENCODINGS.contains(&name.as_str())))
}
