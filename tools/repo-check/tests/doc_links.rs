//! Every relative link in a Markdown file of the repository resolves.
//!
//! A link names a file or folder that exists, and a `#fragment` names a
//! heading of the Markdown file it points at, spelled as GitHub spells the
//! anchor of a heading: lower case, punctuation dropped but `-` and `_`,
//! each space a `-`, a repeated heading numbered `-1`, `-2`. A link to
//! `http`, `https` or `mailto` is not read: this test opens no connection.
//! `CHANGELOG.md` and `docs/releases/` are read like every other page.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Every `.md` file under `dir`, but those in a folder named `target` or
/// `.git`. A link to a folder is not followed, so a loop cannot walk forever.
fn markdown_files(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if kind.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n != "target" && n != ".git")
            {
                markdown_files(&path, found)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "md") {
            found.push(path);
        }
    }
    Ok(())
}

/// The lines of `text` that are not in a fenced code block, with their
/// 1-based numbers.
fn prose_lines(text: &str) -> Vec<(usize, &str)> {
    let mut fence: Option<(char, usize)> = None;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let run = marker.map_or(0, |m| trimmed.chars().take_while(|c| *c == m).count());
        match (fence, marker) {
            (None, Some(m)) if run >= 3 => fence = Some((m, run)),
            (Some((open, len)), Some(m)) if m == open && run >= len => fence = None,
            (None, _) => lines.push((index + 1, line)),
            _ => {}
        }
    }
    lines
}

/// `text` with each code span blanked, so a link written as an example in
/// backticks is not read. A span may run over several lines.
fn without_code_spans(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '`' {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let run = chars[at..].iter().take_while(|c| **c == '`').count();
        let mut close = None;
        let mut scan = at + run;
        while scan < chars.len() {
            if chars[scan] == '`' {
                let len = chars[scan..].iter().take_while(|c| **c == '`').count();
                if len == run {
                    close = Some(scan);
                    break;
                }
                scan += len;
            } else {
                scan += 1;
            }
        }
        if let Some(close) = close {
            // A line break inside the span stays, so line numbers hold.
            out.extend(
                chars[at..close + run]
                    .iter()
                    .map(|c| if *c == '\n' { '\n' } else { ' ' }),
            );
            at = close + run;
        } else {
            out.push_str(&"`".repeat(run));
            at += run;
        }
    }
    out
}

/// The lines of the prose of `text`, with their numbers and each code span
/// blanked, as paragraphs: a span that starts in one line ends in a later one.
fn link_lines(text: &str) -> Vec<(usize, String)> {
    let mut paragraphs: Vec<(usize, Vec<&str>)> = Vec::new();
    let mut last = 0;
    for (number, line) in prose_lines(text) {
        if line.trim().is_empty() {
            last = 0;
        } else if last != 0 && number == last + 1 {
            last = number;
            if let Some((_, lines)) = paragraphs.last_mut() {
                lines.push(line);
            }
        } else {
            last = number;
            paragraphs.push((number, vec![line]));
        }
    }
    let mut found = Vec::new();
    for (first, lines) in paragraphs {
        let cleaned = without_code_spans(&lines.join("\n"));
        for (offset, line) in cleaned.split('\n').enumerate() {
            found.push((first + offset, line.to_string()));
        }
    }
    found
}

/// The destination of each inline link `[text](destination)` and each
/// reference definition `[label]: destination` in `line`, which has no code
/// span (see [`link_lines`]).
fn destinations(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() < 4 && trimmed.starts_with('[') {
        if let Some((_, rest)) = trimmed.split_once("]:") {
            if let Some(word) = rest.split_whitespace().next() {
                found.push(word.trim_matches(['<', '>']).to_string());
            }
        }
    }
    let mut rest = line;
    while let Some(at) = rest.find("](") {
        let after = &rest[at + 2..];
        let mut depth = 0usize;
        let mut end = after.len();
        for (index, c) in after.char_indices() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = index;
                    break;
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        let inside = after[..end].trim();
        let word = if let Some(angled) = inside.strip_prefix('<') {
            angled.split('>').next().unwrap_or("")
        } else {
            inside.split_whitespace().next().unwrap_or("")
        };
        if !word.is_empty() {
            found.push(word.to_string());
        }
        rest = &after[end.min(after.len())..];
    }
    found
}

/// Whether `destination` leaves the repository: it starts with a scheme.
fn is_external(destination: &str) -> bool {
    destination.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

/// The text of a heading as it reads, without the Markdown around it:
/// backticks and emphasis marks dropped, a link as its text.
fn heading_text(heading: &str) -> String {
    let mut text = String::new();
    let mut rest = heading;
    while let Some(at) = rest.find('[') {
        text.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match (after.find("]("), after.find(']')) {
            (Some(close), Some(first)) if close == first => {
                let tail = &after[close + 2..];
                text.push_str(&after[..close]);
                rest = tail.find(')').map_or("", |end| &tail[end + 1..]);
            }
            _ => {
                text.push('[');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    text.replace(['`', '*'], "")
}

/// GitHub's anchor for a heading: lower case, only letters, digits, `-` and
/// `_` kept, each space a `-`.
fn slug(heading: &str) -> String {
    heading_text(heading)
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// The anchors a Markdown text offers: one for each heading, numbered when
/// the same heading comes again, and each `id` or `name` of an HTML anchor.
fn anchors(text: &str) -> HashSet<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut found = HashSet::new();
    for (_, line) in prose_lines(text) {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && line.len() - line.trim_start().len() == 0 {
            if let Some(title) = line[hashes..].strip_prefix(' ') {
                let title = title.trim_end().trim_end_matches('#').trim_end();
                let base = slug(title);
                let repeats = seen.iter().filter(|s| **s == base).count();
                seen.push(base.clone());
                found.insert(if repeats == 0 {
                    base
                } else {
                    format!("{base}-{repeats}")
                });
            }
        }
        for key in ["id=\"", "name=\""] {
            let mut rest = line;
            while let Some(at) = rest.find(key) {
                let after = &rest[at + key.len()..];
                if let Some(end) = after.find('"') {
                    found.insert(after[..end].to_string());
                }
                rest = after;
            }
        }
    }
    found
}

/// `destination` with `%20`-style escapes read.
fn unescaped(destination: &str) -> String {
    let bytes = destination.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What is wrong with `destination`, a link written in the file `from`, or
/// nothing when it resolves.
fn broken(root: &Path, from: &Path, destination: &str) -> Result<Option<String>, String> {
    if is_external(destination) {
        return Ok(None);
    }
    let (path, fragment) = match destination.split_once('#') {
        Some((path, fragment)) => (path, Some(unescaped(fragment))),
        None => (destination, None),
    };
    let path = unescaped(path.split('?').next().unwrap_or(""));
    let target = if path.is_empty() {
        from.to_path_buf()
    } else if let Some(absolute) = path.strip_prefix('/') {
        root.join(absolute)
    } else {
        from.parent().unwrap_or(root).join(&path)
    };
    if !target.exists() {
        return Ok(Some(format!("`{path}` does not exist")));
    }
    let Some(fragment) = fragment.filter(|f| !f.is_empty()) else {
        return Ok(None);
    };
    if !target.is_file() || target.extension().is_none_or(|ext| ext != "md") {
        return Ok(None);
    }
    let text = fs::read_to_string(&target)
        .map_err(|e| format!("cannot read {}: {e}", target.display()))?;
    if anchors(&text).contains(&fragment.to_lowercase()) {
        Ok(None)
    } else {
        Ok(Some(format!(
            "`#{fragment}` is not a heading of {}",
            target.strip_prefix(root).unwrap_or(&target).display()
        )))
    }
}

#[test]
fn every_relative_link_and_fragment_of_a_markdown_file_resolves() -> Result<(), String> {
    let root = root();
    let mut files = Vec::new();
    markdown_files(&root, &mut files)?;
    assert!(
        files.len() > 20,
        "found {} Markdown files: is the walk looking in the right place?",
        files.len()
    );
    let mut problems = Vec::new();
    for file in &files {
        let text =
            fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let shown = file
            .strip_prefix(&root)
            .unwrap_or(file)
            .display()
            .to_string();
        for (number, line) in link_lines(&text) {
            for destination in destinations(&line) {
                if let Some(why) = broken(&root, file, &destination)? {
                    problems.push(format!("{shown}:{number}: ({destination}) {why}"));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "these links do not resolve:\n{}",
        problems.join("\n")
    );
    Ok(())
}

#[test]
fn a_heading_is_slugged_as_github_does() {
    assert_eq!(slug("The `timing` job"), "the-timing-job");
    assert_eq!(slug("What's new? (1.0)"), "whats-new-10");
    assert_eq!(slug("a_b - c"), "a_b---c");
    assert_eq!(slug("See [the guide](x.md) now"), "see-the-guide-now");
    assert_eq!(slug("**Bold** and *it*"), "bold-and-it");
}

#[test]
fn a_repeated_heading_is_numbered_and_a_fence_hides_headings() {
    let text = "# A\n## B\n## B\n```\n# not\n```\n<a id=\"x\"></a>\n";
    let found = anchors(text);
    for name in ["a", "b", "b-1", "x"] {
        assert!(found.contains(name), "{name}");
    }
    assert!(!found.contains("not"));
}

#[test]
fn the_links_of_a_line_are_found_outside_code() {
    let lines = link_lines("see [a](b.md#c) and [d](<e f.md> \"t\") and `[x](y)`\n");
    assert_eq!(destinations(&lines[0].1), ["b.md#c", "e f.md"]);
    let lines = link_lines("a `code\nspan ](x)` b [c](d.md)\n");
    assert_eq!(lines.len(), 2);
    assert_eq!(destinations(&lines[1].1), ["d.md"]);
    assert_eq!(lines[1].0, 2);
    assert_eq!(destinations("[ref]: ../x.md#y"), ["../x.md#y"]);
    assert_eq!(destinations("[a](f_(1).md)"), ["f_(1).md"]);
    assert!(is_external("https://x.y/z"));
    assert!(is_external("mailto:a@b.c"));
    assert!(!is_external("a/b.md#c:d"));
}

#[test]
fn a_missing_file_and_a_missing_heading_are_reported() -> Result<(), String> {
    let root = root();
    let from = root.join("README.md");
    assert!(broken(&root, &from, "no/such/file.md")?.is_some());
    assert!(broken(&root, &from, "CONTRIBUTING.md#no-such-heading-here")?.is_some());
    assert!(broken(&root, &from, "CONTRIBUTING.md#contents")?.is_none());
    assert!(broken(&root, &from, "https://example.com/x")?.is_none());
    assert!(broken(&root, &from, "crates/core/src/lib.rs#L10")?.is_none());
    Ok(())
}
